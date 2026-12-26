//! The table explorer's model: the table list with its filter, the four
//! tabs (columns, preview, SQL, result), the request that is running, and
//! what the view reads off them. No I/O, no clock.

use super::effects::DbAsk;
use super::grid_view::GridView;
use crate::domain::functions::ask_prompt::{AskedColumn, Dialect, FailedCode};
use crate::domain::types::CellValue;
use crate::domain::types::database::DbResult;
use crate::domain::types::dataset::SqlFault;
use crate::shell::tui::ask_box::AskBox;
use crate::shell::tui::components::LineInput;

/// What the tables are read from, where the two read differently.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reads {
    /// A database: `kurama db`.
    Database,
    /// CSV, JSONL and Parquet files: `kurama data`.
    Files,
}

/// What the header says about the open database or files, and the command
/// that opened them.
pub struct DbSummary {
    pub reads: Reads,
    /// The `[db.*]` or `[data.*]` name, or the file.
    pub name: String,
    /// The engine and the version it reported.
    pub engine: String,
    /// The database (or file) that is read.
    pub database: String,
    /// How it is reached, when not directly: `via ssm <instance>` for a
    /// tunnel, `as <profile>` for a role that signs.
    pub access: Option<String>,
    /// The words of the command that reads the same, without an operation.
    pub command: Vec<String>,
    /// The SQL a statement is written in, and the rows of it that are shown.
    pub dialect: Dialect,
    pub max_rows: usize,
}

/// One row of the table list.
pub struct TableEntry {
    pub schema: String,
    pub name: String,
    /// `table` or `view`, as the catalog said.
    pub kind: String,
    /// Read for a question to an AI.
    pub columns: Option<ReadColumns>,
}

/// The columns of a table, or why they cannot be read.
pub type ReadColumns = Result<Vec<AskedColumn>, String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::VariantArray)]
pub enum Tab {
    Columns,
    Preview,
    Sql,
    Result,
}

impl Tab {
    pub fn title(self) -> &'static str {
        match self {
            Self::Columns => "Columns",
            Self::Preview => "Preview",
            Self::Sql => "SQL",
            Self::Result => "Result",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Columns => Self::Preview,
            Self::Preview => Self::Sql,
            Self::Sql => Self::Result,
            Self::Result => Self::Columns,
        }
    }

    pub fn previous(self) -> Self {
        match self {
            Self::Columns => Self::Result,
            Self::Preview => Self::Columns,
            Self::Sql => Self::Preview,
            Self::Result => Self::Sql,
        }
    }
}

/// Which side has the keys. On a compact terminal it is also the side that
/// is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Tables,
    Detail,
}

/// A result on one tab, with the selected cell.
pub struct Grid {
    /// What it is the answer to.
    pub ask: DbAsk,
    pub result: DbResult,
    /// What is missing from the result although it was not cut.
    pub note: Option<String>,
    pub elapsed_ms: u64,
    pub row: usize,
    pub column: usize,
    /// See `layout::first_shown`: of the rows, and of the columns.
    pub first: (usize, usize),
    /// What it is shown as.
    pub view: GridView,
}

/// The request that is running.
pub struct Running {
    pub ask: DbAsk,
    pub elapsed_secs: u64,
    /// `Esc` was pressed; the answer is on its way.
    pub stopping: bool,
}

pub enum DbModal {
    Help,
    /// The whole of one cell.
    Cell(CellDetail),
    Error(String),
    /// The database refused the statement, which an AI can correct.
    StatementError(String),
    /// `DbModel::ask`.
    Ask,
}

pub struct CellDetail {
    pub column: String,
    pub data_type: Option<String>,
    pub base64: bool,
    /// `None` for NULL.
    pub value: Option<String>,
}

/// Who reads the next key. The last row and the key handler both ask, so that
/// neither has an order of its own. A request that runs is not among them: it
/// takes `Esc` alone, once nothing is open that `Esc` closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyReader {
    Modal,
    /// The filter of the tables.
    Filter,
    /// The column looked for.
    Find,
    /// The statement being typed.
    Sql,
    /// The question to an AI.
    Question,
    Pane,
}

impl KeyReader {
    pub fn takes_text(self) -> bool {
        match self {
            Self::Filter | Self::Find | Self::Sql | Self::Question => true,
            Self::Modal | Self::Pane => false,
        }
    }
}

pub struct DbModel {
    pub summary: DbSummary,
    pub tables: Vec<TableEntry>,
    /// Where the next page of the list starts; `None` once the list is whole.
    pub more_tables: Option<(String, String)>,
    /// The first page has arrived.
    pub tables_loaded: bool,
    /// Indices into `tables` that match the filter.
    pub filtered: Vec<usize>,
    /// Index into `filtered`.
    pub selected: usize,
    /// See `layout::first_shown`.
    pub first: usize,
    pub search: LineInput,
    pub searching: bool,
    /// The column looked for in the grid that is shown.
    pub find: LineInput,
    pub finding: bool,
    pub focus: Focus,
    pub tab: Tab,
    pub columns: Option<Grid>,
    pub preview: Option<Grid>,
    pub result: Option<Grid>,
    pub sql: LineInput,
    /// The question to an AI, also while its box is closed.
    pub ask: AskBox,
    pub running: Option<Running>,
    /// How the last request ended when it brought no result and no box says
    /// so: a stop, or a failure while a statement was typed.
    pub last_stop: Option<String>,
    /// What was wrong with the statement that ran last, shown under it.
    pub sql_fault: Option<SqlFault>,
    /// The statement that ran last, where it failed, for an AI to correct it.
    pub failed: Option<FailedCode>,
    pub modal: Option<DbModal>,
    /// One line in the header until the next key.
    pub notice: Option<String>,
    pub should_exit: bool,
}

impl DbModel {
    pub fn new(summary: DbSummary) -> Self {
        Self {
            summary,
            tables: Vec::new(),
            more_tables: None,
            tables_loaded: false,
            filtered: Vec::new(),
            selected: 0,
            first: 0,
            search: LineInput::default(),
            searching: false,
            find: LineInput::default(),
            finding: false,
            focus: Focus::Tables,
            tab: Tab::Columns,
            columns: None,
            preview: None,
            result: None,
            sql: LineInput::default(),
            ask: AskBox::default(),
            // The runtime sends it as the screen opens.
            running: Some(Running {
                ask: DbAsk::Tables { after: None },
                elapsed_secs: 0,
                stopping: false,
            }),
            last_stop: None,
            sql_fault: None,
            failed: None,
            modal: None,
            notice: None,
            should_exit: false,
        }
    }

    pub fn selected_table(&self) -> Option<&TableEntry> {
        self.tables.get(*self.filtered.get(self.selected)?)
    }

    pub fn key_reader(&self) -> KeyReader {
        if self.asks() && self.ask.takes_text() {
            KeyReader::Question
        } else if self.modal.is_some() {
            KeyReader::Modal
        } else if self.searching {
            KeyReader::Filter
        } else if self.finding {
            KeyReader::Find
        } else if self.types_sql() {
            KeyReader::Sql
        } else {
            KeyReader::Pane
        }
    }

    /// Whether the box of the question to an AI is open.
    pub fn asks(&self) -> bool {
        matches!(self.modal, Some(DbModal::Ask))
    }

    /// Whether the statement is what is being edited.
    pub fn types_sql(&self) -> bool {
        self.focus == Focus::Detail && self.tab == Tab::Sql
    }

    /// The grid of the current tab; the SQL tab has none.
    pub fn grid(&self) -> Option<&Grid> {
        match self.tab {
            Tab::Columns => self.columns.as_ref(),
            Tab::Preview => self.preview.as_ref(),
            Tab::Result => self.result.as_ref(),
            Tab::Sql => None,
        }
    }

    pub fn grid_mut(&mut self) -> Option<&mut Grid> {
        match self.tab {
            Tab::Columns => self.columns.as_mut(),
            Tab::Preview => self.preview.as_mut(),
            Tab::Result => self.result.as_mut(),
            Tab::Sql => None,
        }
    }

    /// The columns of the current grid whose name has the text looked for:
    /// rows of the Columns tab, columns of the others.
    pub fn found_columns(&self) -> Vec<usize> {
        let query = self.find.as_str().to_lowercase();
        let Some(grid) = self.grid().filter(|_| !query.is_empty()) else {
            return Vec::new();
        };
        let has = |name: &str| name.to_lowercase().contains(&query);
        let position = |(index, found): (usize, bool)| found.then_some(index);
        if self.tab == Tab::Columns {
            let name =
                |row: &Vec<CellValue>| row.first().and_then(CellValue::as_str).is_some_and(has);
            let rows = grid.result.rows.iter();
            rows.map(name).enumerate().filter_map(position).collect()
        } else {
            let columns = grid.result.columns.iter();
            columns
                .map(|column| has(&column.name))
                .enumerate()
                .filter_map(position)
                .collect()
        }
    }

    /// The filter is on the names already fetched; the server is not asked.
    pub(super) fn apply_search(&mut self) {
        let query = self.search.as_str().to_lowercase();
        self.filtered = self
            .tables
            .iter()
            .enumerate()
            .filter(|(_, table)| {
                query.is_empty()
                    || format!("{}.{}", table.schema, table.name)
                        .to_lowercase()
                        .contains(&query)
            })
            .map(|(index, _)| index)
            .collect();
        self.selected = self.selected.min(self.filtered.len().saturating_sub(1));
    }
}

/// The line under a result: how many rows, how long, and whether the
/// result itself was cut -- which is different from a cell cut to fit.
pub fn result_status(grid: &Grid) -> String {
    let result = &grid.result;
    let mut line = format!(
        "{} row{}  {} ms",
        result.row_count,
        if result.row_count == 1 { "" } else { "s" },
        grid.elapsed_ms
    );
    if let Some(reason) = result.stop_reason() {
        let bound = match reason {
            crate::domain::types::database::DbStopReason::MaxRows => "max_rows",
            crate::domain::types::database::DbStopReason::MaxResultBytes => "max_result_bytes",
        };
        line.push_str(&format!("  truncated at {bound}, more rows exist"));
    }
    line
}
