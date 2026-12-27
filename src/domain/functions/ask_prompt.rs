//! What a person's question to an AI is copied with, so that the answer runs
//! here: the engine and the tables with their columns, or the paths of a
//! response. Names and types only: no value of a row or of a response, no host,
//! no user and no path of a file.

use std::collections::{HashMap, HashSet};

use super::jq_completion::field_path;
use crate::domain::types::json_shape::JsonShape;
use crate::domain::types::limits::{ASK, SHAPE};

/// The first line of each prompt, by which one that is pasted back is known.
const SQL_TASK: &str = "Write one SQL statement that answers a question about my data.";
const JQ_TASK: &str = "Write one jq filter that answers a question about a JSON response.";

/// Else an AI asks back, leaves the condition out, or it finds nothing and nobody
/// knows why. What is beside the code is not seen where the answer comes by itself.
const NO_VALUES: &str = "I give no values. Where the question needs one, compare with the likely \
                         one, and name it in a comment on the first line, for me to check.";

pub fn is_prompt(pasted: &str) -> bool {
    [SQL_TASK, JQ_TASK]
        .iter()
        .any(|task| pasted.trim_start().starts_with(task))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    pub text: String,
    /// What is in it beside the question, for the box: `4 tables, 31 columns`.
    pub contents: String,
}

/// The last statement or filter, where it failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedCode {
    pub code: String,
    /// Without what the engine repeats of a row: see [`describe_rejection`].
    pub error: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SqlEngine {
    Sqlite,
    Postgresql,
    AuroraDsql,
    Mysql,
    DuckDb,
}

/// The SQL that runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dialect {
    engine: SqlEngine,
    version: Option<String>,
    default_schema: Option<String>,
}

impl Dialect {
    /// `version` as the server reports it, of which the number is kept: a
    /// package or a host can follow it. The tables of `default_schema` are
    /// written without it.
    pub fn new(engine: SqlEngine, version: Option<&str>, default_schema: Option<&str>) -> Self {
        let number = version.and_then(|version| version.split_whitespace().next());
        Self {
            engine,
            version: number.map(|number| number.trim_start_matches('v').to_owned()),
            default_schema: default_schema.map(str::to_owned),
        }
    }

    fn name(&self) -> String {
        let named = |name: &str| match &self.version {
            Some(version) => format!("{name} {version}"),
            None => name.to_owned(),
        };
        match self.engine {
            SqlEngine::Sqlite => named("SQLite"),
            SqlEngine::Postgresql => named("PostgreSQL"),
            SqlEngine::AuroraDsql => format!(
                "Amazon Aurora DSQL: {}, without what DSQL does not support",
                named("PostgreSQL")
            ),
            SqlEngine::Mysql => named("MySQL"),
            SqlEngine::DuckDb => named("DuckDB"),
        }
    }

    /// The table as a statement reads it.
    pub fn table_name(&self, schema: &str, name: &str) -> String {
        let is_default = schema.is_empty() || self.default_schema.as_deref() == Some(schema);
        match is_default {
            true => self.identifier(name),
            false => format!("{}.{}", self.identifier(schema), self.identifier(name)),
        }
    }

    /// The name as a statement has it: in quotes where it needs them for its
    /// letters. A reserved word is left to the AI, which knows them.
    fn identifier(&self, name: &str) -> String {
        let folds_case = matches!(self.engine, SqlEngine::Postgresql | SqlEngine::AuroraDsql);
        let is_plain = |c: char| {
            c == '_'
                || c.is_ascii_digit()
                || c.is_ascii_lowercase()
                || c.is_ascii_uppercase() && !folds_case
        };
        let is_name = name.starts_with(|c: char| !c.is_ascii_digit()) && name.chars().all(is_plain);
        let quote = if self.engine == SqlEngine::Mysql {
            "`"
        } else {
            "\""
        };
        match is_name {
            true => name.to_owned(),
            false => format!("{quote}{}{quote}", name.replace(quote, &quote.repeat(2))),
        }
    }
}

/// A column as the prompt has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskedColumn {
    pub name: String,
    pub data_type: Option<String>,
    /// Its key and what it refers to, or how it is read.
    pub note: Option<String>,
}

/// A table, its name as a statement has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskedTable<'a> {
    pub name: String,
    /// Empty where only the name is known, or asked for.
    pub columns: &'a [AskedColumn],
}

pub struct SqlQuestion<'a> {
    pub question: &'a str,
    pub failed: Option<&'a FailedCode>,
    pub dialect: &'a Dialect,
    pub max_rows: usize,
    /// The ones the question is about first.
    pub tables: Vec<AskedTable<'a>>,
    /// The list goes on where it was not read yet.
    pub more_tables: bool,
    /// Characters that the tables may have: `ASK.schema_chars`, or fewer for an
    /// AI that has less room.
    pub schema_chars: usize,
}

pub fn sql_prompt(asked: &SqlQuestion) -> Prompt {
    let dialect = asked.dialect;
    let mut text = opening(SQL_TASK, asked.question, "sql", "statement", asked.failed);
    let source = match dialect.engine {
        SqlEngine::DuckDb => "It runs over files",
        _ => "It runs in a read-only transaction",
    };
    text.push_str(&format!(
        "\nThe SQL is that of {}.\n\n\
         - Write one SELECT, WITH before it where it helps. {source}, without parameters.\n\
         - I see at most {} rows: count or sum in the statement, or add a LIMIT.\n\
         - Use only the tables and columns below, with their names as they are here, \
         and quote one that is a reserved word.\n\
         - Answer with the statement in one ```sql code block.\n\
         - {NO_VALUES}\n",
        dialect.name(),
        asked.max_rows,
    ));
    if asked.tables.iter().any(has_mixed_column) {
        text.push_str(
            "- A column that is marked as mixed has values of several types and is read as text: \
             TRY_CAST makes one a number.\n",
        );
    }
    let mut left = asked.schema_chars;
    let mut described = Vec::new();
    let mut named = Vec::new();
    let mut unnamed = 0;
    let mut columns = 0;
    for table in &asked.tables {
        let (line, shown) = table_line(dialect, table, left);
        if shown > 0 {
            left = left.saturating_sub(line.chars().count());
            columns += shown;
            described.push(line);
        } else if table.name.chars().count() < left {
            left -= table.name.chars().count();
            named.push(table.name.as_str());
        } else {
            unnamed += 1;
        }
    }
    if !described.is_empty() {
        text.push_str(&format!("\nThe tables:\n\n{}\n", described.join("\n")));
    }
    if !named.is_empty() {
        text.push_str(&format!(
            "\nTables of which I give only the name; ask for the columns of one you need: {}\n",
            named.join(", ")
        ));
    }
    if unnamed > 0 || asked.more_tables {
        text.push_str("\nThere are more tables, which are not named here.\n");
    }
    let mut contents = vec![
        counted(described.len(), "table"),
        counted(columns, "column"),
    ];
    if !named.is_empty() {
        contents.push(format!("{} more by name", named.len()));
    }
    contents.push("no rows".into());
    Prompt {
        text,
        contents: contents.join(", "),
    }
}

const MIXED: &str = "mixed";

impl AskedColumn {
    /// Of a SQLite file, with values of several types, which DuckDB reads as text.
    pub fn mixed(name: String, data_type: Option<String>) -> Self {
        Self {
            name,
            data_type,
            note: Some(MIXED.into()),
        }
    }
}

fn has_mixed_column(table: &AskedTable) -> bool {
    let mut notes = table.columns.iter().map(|column| column.note.as_deref());
    notes.any(|note| note == Some(MIXED))
}

/// The table and as many of its columns as `room` has characters for, and how
/// many these are.
fn table_line(dialect: &Dialect, table: &AskedTable, room: usize) -> (String, usize) {
    let mut line = format!("{}(", table.name);
    let mut length = line.chars().count();
    let mut shown = 0;
    for column in table.columns {
        let name = dialect.identifier(&column.name);
        let data_type = column.data_type.as_deref().map(without_many_fields);
        let words = [Some(name), data_type, column.note.clone()];
        let words: Vec<_> = words.into_iter().flatten().collect();
        let separator = if shown == 0 { "" } else { ", " };
        let column = format!("{separator}{}", words.join(" "));
        length += column.chars().count();
        if length > room {
            break;
        }
        line.push_str(&column);
        shown += 1;
    }
    if shown < table.columns.len() {
        line.push_str(&format!(
            ", and {} more columns",
            table.columns.len() - shown
        ));
    }
    line.push(')');
    (line, shown)
}

/// DuckDB writes the keys of a JSON object into the type of its column. Where
/// they are many, they are data, as in [`value_of_map`].
fn without_many_fields(data_type: &str) -> String {
    let outside_names = data_type.split('"').step_by(2);
    let commas: usize = outside_names.map(|text| text.matches(',').count()).sum();
    match (data_type.find('('), data_type.rfind(')')) {
        (Some(start), Some(end)) if commas >= ASK.object_keys => format!(
            "{}(many fields, which I leave out{}",
            &data_type[..start],
            &data_type[end..]
        ),
        _ => data_type.to_owned(),
    }
}

pub struct JqQuestion<'a> {
    pub question: &'a str,
    pub failed: Option<&'a FailedCode>,
    pub shape: &'a JsonShape,
    /// Characters that the paths may have.
    pub schema_chars: usize,
}

/// What the engine of kurama has of jq, and what it has not, of what an AI
/// could write. `jq::tests` holds both.
pub const JQ_VERSION: &str = "jq 1.7";
pub const JQ_WITHOUT: [&str; 11] = [
    "input",
    "inputs",
    "env",
    "$ENV",
    "$__loc__",
    "?//",
    "tostream",
    "fromstream",
    "truncate_stream",
    "JOIN",
    "format",
];

pub fn jq_prompt(asked: &JqQuestion) -> Prompt {
    let mut text = opening(JQ_TASK, asked.question, "jq", "filter", asked.failed);
    text.push_str(&format!(
        "\nThe filter runs as in {JQ_VERSION}, but without {}.\n\n\
         - I see the results as text, a line for each: a string without its quotes, anything else as JSON.\n\
         - Use only the paths below. They are those of the fullest of the first {} items of a list, \
         and of one value of an object whose keys I leave out: in another one, a field can be null, \
         missing or of another type.\n\
         - `-x` is for numbers: for a text or a date, sort_by(...) | reverse has the last one first.\n\
         - Answer with the filter in one ```jq code block, without the jq command around it.\n\
         - {NO_VALUES}\n\n\
         The paths of the response and their types:\n\n",
        JQ_WITHOUT.join(", "),
        SHAPE.items,
    ));
    let mut paths = Vec::new();
    list_paths(asked.shape, ".", &mut paths);
    let mut left = asked.schema_chars;
    let mut shown = 0;
    for (path, kind) in &paths {
        let line = format!("{path}  {kind}\n");
        match left.checked_sub(line.chars().count()) {
            Some(room) => left = room,
            None => break,
        }
        text.push_str(&line);
        shown += 1;
    }
    if shown < paths.len() {
        text.push_str(&format!(
            "\nThere are {} more paths.\n",
            paths.len() - shown
        ));
    }
    let contents = format!(
        "{}: the names of fields and their types",
        counted(shown, "path")
    );
    Prompt { text, contents }
}

/// The kinds of the shape alone: its samples are values of the response.
fn list_paths(shape: &JsonShape, path: &str, paths: &mut Vec<(String, String)>) {
    let kind = kind(shape);
    match shape {
        JsonShape::Object(fields) => match value_of_map(fields) {
            Some(value) => {
                let count = fields.len();
                paths.push((
                    path.to_owned(),
                    format!("{kind} with {count} keys, which I leave out"),
                ));
                list_paths(value, &format!("{path}[]"), paths);
            }
            None => {
                paths.push((path.to_owned(), kind.into()));
                for (name, field) in fields {
                    list_paths(field, &field_path(path, name), paths);
                }
            }
        },
        JsonShape::Array { item, .. } => {
            paths.push((path.to_owned(), kind.into()));
            list_paths(item, &format!("{path}[]"), paths);
        }
        JsonShape::Unknown | JsonShape::Scalar { .. } => paths.push((path.to_owned(), kind.into())),
    }
}

fn kind(shape: &JsonShape) -> &'static str {
    match shape {
        JsonShape::Unknown => "any type",
        JsonShape::Object(_) => "object",
        JsonShape::Array { .. } => "array",
        JsonShape::Scalar { kind, .. } => kind,
    }
}

/// The first value of an object whose keys are data, as IDs are, and no names of
/// fields: there are many, and nine of ten values are of one kind, `null` aside.
fn value_of_map(fields: &[(String, JsonShape)]) -> Option<&JsonShape> {
    if fields.len() <= ASK.object_keys {
        return None;
    }
    let kind = |(_, value): &(String, JsonShape)| match kind(value) {
        "integer" => "number",
        kind => kind,
    };
    let mut counts = HashMap::new();
    for field in fields {
        *counts.entry(kind(field)).or_insert(0) += 1;
    }
    let nulls = counts.get("null").copied().unwrap_or(0);
    let (most, count) = counts
        .into_iter()
        .max_by_key(|(kind, n)| (*kind != "null", *n))?;
    let is_map = count * 10 >= (fields.len() - nulls) * 9;
    let first = fields.iter().find(|field| kind(field) == most);
    first.filter(|_| is_map).map(|(_, value)| value)
}

/// The task, the question and what the last answer failed with.
fn opening(
    task: &str,
    question: &str,
    language: &str,
    what: &str,
    failed: Option<&FailedCode>,
) -> String {
    let mut text = format!("{task}\n");
    if !question.trim().is_empty() {
        text.push_str(&format!("\nThe question: {}\n", question.trim()));
    }
    if let Some(FailedCode { code, error }) = failed {
        text.push_str(&format!(
            "\nThis {what} failed; correct it:\n\n```{language}\n{code}\n```\n\nThe error: {error}\n"
        ));
    }
    text
}

fn counted(count: usize, what: &str) -> String {
    format!("{count} {what}{}", if count == 1 { "" } else { "s" })
}

/// What SQLite, PostgreSQL and MySQL write themselves where a statement names or
/// joins something wrongly, and the types they name. Another word can be of a row.
const SERVER_WORDS: &str = "\
    a access after aggregate aggregates alias aliases all allowed ambiguous an and any are \
    argument arguments as at bad be before between big bigint blob boolean both but by bytea \
    cannot cast character check circular clause collation column columns come constant contains \
    context corresponds could count create data database datatype date default defined denied \
    dependent derived determine different distinct do does doesn double each end entry error \
    every exactly exist exists expected expression expressions field for format from function \
    functionally functions group grouping has have having in incompatible incomplete incorrect \
    index input int integer interval into invalid is it item json jsonb left limit line list \
    malformed manual many match matched maximum may mismatch missing misuse misused mixed mode \
    module more must mysql name names native natural near no non nonaggregated not null number \
    numbers numeric of on once one only operator or order out over overflow parameter parameters \
    path permission positive precision present privilege query quoted range real record \
    recursive reference references relation requested required result returns right role row \
    rows same schema second select selected selects server set should smallint specified sql \
    statement string sub subquery such supplied syntax t table tables take term terms text than \
    that the there time timestamp to token too twice type types unable union unique unknown \
    unrecognized unterminated usage use used user using uuid value values varying version view \
    were when where which wide window with within without wrong you your zone";

const WITHHELD: &str = "I leave out its text, which can repeat a value";

/// What a database said of a `statement` that failed. An SQLSTATE outside class
/// 42 comes of the rows, so only the code is told. An error of class 42, or of
/// SQLite, which has no classes, is told in the words of the statement and of
/// servers: any other can be of a row too.
pub fn describe_rejection(code: &str, message: &str, statement: &str) -> String {
    let is_state = code.len() == 5;
    // Of the account it is where a user is named, as `'app'@'10.0.0.9'`.
    if is_state && (!code.starts_with("42") || message.contains("'@'")) {
        return format!("SQLSTATE {code} ({WITHHELD})");
    }
    let message = known_words(message, statement);
    match is_state {
        true => format!("SQLSTATE {code}: {message}"),
        false => message,
    }
}

/// The message with one mark for all other words in a row.
fn known_words(message: &str, statement: &str) -> String {
    let is_letter = |c: &char| c.is_alphanumeric() || *c == '_' || !c.is_ascii();
    let of_statement = statement.split(|c| !is_letter(&c));
    let known: HashSet<String> = of_statement
        .chain(SERVER_WORDS.split_whitespace())
        .map(str::to_lowercase)
        .collect();
    let (mut told, mut between) = (String::new(), String::new());
    let mut is_cut = false;
    let message: Vec<char> = message.chars().collect();
    for piece in message.chunk_by(|a, b| is_letter(a) == is_letter(b)) {
        let text: String = piece.iter().collect();
        if !is_letter(&piece[0]) {
            between = text;
            continue;
        }
        let was_cut = std::mem::replace(&mut is_cut, !known.contains(&text.to_lowercase()));
        if !(is_cut && was_cut) {
            told.push_str(&between);
            told.push_str(if is_cut { "…" } else { &text });
        }
        between.clear();
    }
    told + &between
}

#[cfg(test)]
#[path = "ask_prompt_tests.rs"]
mod tests;
