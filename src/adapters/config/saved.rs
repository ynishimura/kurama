//! config.toml as it is saved, read for its syntax only: the units it holds, their keys, and their values with literal secrets redacted.
//!
//! A unit is a fixed table ([`FIXED`]) or one entry of a named table
//! ([`NAMED`]), as `auth.github`. `kurama config add` adds sections whole and
//! refuses to add one twice: a unit, or a table below a fixed one. Nothing here
//! reads the file into [`super::Config`], so a file that is valid TOML but not a
//! valid configuration can still be shown.

use std::str::FromStr;

use serde_json::{Map, Value as Json};
use toml_edit::{DocumentMut, Item, Key, Table, TableLike, Value};

use super::line_of;
use crate::adapters::error::CoreError;
use crate::domain::types::SecretRef;
use crate::domain::types::http::is_secret_header;

/// The top-level tables that are units whole.
pub const FIXED: [&str; 9] = [
    "core",
    "aws",
    "onepassword",
    "openapi",
    "agent",
    "audit",
    "mcp",
    "obsidian",
    "tui",
];

/// The top-level tables whose entries are units of their own.
pub const NAMED: [&str; 5] = ["auth", "api", "data", "db", "s3"];

/// What a literal secret is shown as.
pub const REDACTED: &str = "<redacted>";

/// A parsed config.toml, or a piece of one, with its comments and order.
#[derive(Clone)]
pub struct Saved {
    pub(super) doc: DocumentMut,
}

/// Text that is not TOML: the line and the parser's message, never the text
/// of the line.
#[derive(Debug)]
pub struct SyntaxError {
    line: Option<usize>,
    message: String,
}

impl SyntaxError {
    /// One line naming `name` (`config.toml`, `the input`) and the line.
    pub fn describe(&self, name: &str) -> String {
        match self.line {
            Some(line) => format!("{name} line {line}: {}", self.message),
            None => format!("{name}: {}", self.message),
        }
    }
}

impl From<SyntaxError> for CoreError {
    /// A syntax error of config.toml itself.
    fn from(error: SyntaxError) -> Self {
        CoreError::config(error.describe("config.toml"))
    }
}

impl Saved {
    pub fn parse(content: &str) -> Result<Self, SyntaxError> {
        DocumentMut::from_str(content)
            .map(|doc| Self { doc })
            .map_err(|error| SyntaxError {
                line: line_of(content, error.span()),
                message: error.message().replace(['\r', '\n'], " "),
            })
    }

    /// Every unit, grouped by top-level table in the order the file first
    /// names each.
    pub fn units(&self) -> Vec<String> {
        let mut units = Vec::new();
        for (key, item) in self.doc.iter() {
            match item.as_table_like() {
                Some(entries) if NAMED.contains(&key) => units.extend(
                    entries
                        .iter()
                        .map(|(name, _)| format!("{key}.{}", Key::new(name).display_repr())),
                ),
                _ => units.push(Key::new(key).display_repr().into_owned()),
            }
        }
        units
    }

    /// The units, except that a fixed table without a header of its own is
    /// named by the tables below it: `[agent.step_functions]` alone can go
    /// into a file that has `[agent]`.
    pub fn sections(&self) -> Vec<String> {
        let mut sections = Vec::new();
        for unit in self.units() {
            match self.get(&unit).and_then(Item::as_table) {
                Some(table) if FIXED.contains(&unit.as_str()) => {
                    name_sections(unit, table, &mut sections);
                }
                _ => sections.push(unit),
            }
        }
        sections
    }

    /// The leaf keys under `unit`, dotted and relative to it.
    pub fn keys(&self, unit: &str) -> Vec<String> {
        let mut keys = Vec::new();
        if let Some(table) = self.get(unit).and_then(Item::as_table_like) {
            leaves("", table, &mut keys);
        }
        keys
    }

    /// The item a dotted key names (`auth.github`, `aws.session_cache.duration`).
    pub fn get(&self, path: &str) -> Option<&Item> {
        let keys = Key::parse(path).ok()?;
        keys.iter()
            .try_fold(self.doc.as_item(), |item, key| item.get(key.get()))
    }

    /// Whether the document holds a key-value pair of its own, outside every
    /// table: appended after a file, it would land in the file's last table.
    pub fn has_top_level_values(&self) -> bool {
        self.doc.iter().any(|(_, item)| match item {
            Item::Table(table) => table.is_dotted(),
            Item::ArrayOfTables(_) => false,
            _ => true,
        })
    }

    /// Replace every secret that is no reference with [`REDACTED`], keeping
    /// a value's comments. The file may be one kurama refuses.
    pub fn redact(&mut self) {
        let file: &mut dyn TableLike = self.doc.as_table_mut();
        redact_user_info(file);
        let of_a_source: Vec<String> = entries(file, "auth")
            .filter_map(|source| source.get("header")?.as_str().map(str::to_ascii_lowercase))
            .collect();
        for api in entries(file, "api") {
            let headers = api.get_mut("headers").and_then(as_table);
            for (name, value) in headers.into_iter().flat_map(|headers| headers.iter_mut()) {
                let name = name.get();
                if is_secret_header(name) || of_a_source.contains(&name.to_ascii_lowercase()) {
                    redact(value);
                }
            }
        }
        for source in entries(file, "auth") {
            redact_key(source, "client_secret");
            redact_key(source, "token");
            match source.get_mut("env").map(|env| env.as_table_like_mut()) {
                Some(Some(env)) => env.iter_mut().for_each(|(_, value)| redact(value)),
                _ => redact_key(source, "env"),
            }
        }
        for database in entries(file, "db") {
            redact_key(database, "password");
        }
        if let Some(mcp) = table_at(file, "mcp") {
            redact_key(mcp, "token");
            for client in entries(mcp, "clients") {
                redact_key(client, "token");
            }
        }
    }

    /// The whole document as TOML, as it was written.
    pub fn text(&self) -> String {
        self.doc.to_string()
    }

    /// The item at `path` as TOML: a value as itself (`"https://x"`), a table
    /// under its own header.
    pub fn text_of(&self, path: &str) -> Option<String> {
        let item = self.get(path)?;
        if let Item::Value(value) = item {
            return Some(format!("{}\n", value.clone().decorated("", "")));
        }
        let keys = Key::parse(path).ok()?;
        let (last, parents) = keys.split_last()?;
        let mut out = DocumentMut::new();
        let mut table = out.as_table_mut();
        for key in parents {
            table = table
                .entry(key.get())
                .or_insert_with(|| {
                    let mut implicit = Table::new();
                    implicit.set_implicit(true);
                    Item::Table(implicit)
                })
                .as_table_mut()?;
        }
        table.insert(last.get(), item.clone());
        Some(out.to_string().trim_start().to_owned())
    }

    /// The whole document as JSON.
    pub fn json(&self) -> Json {
        table_json(self.doc.as_table())
    }

    /// The item at `path` as JSON.
    pub fn json_of(&self, path: &str) -> Option<Json> {
        self.get(path).map(item_json)
    }
}

/// Take the item at `path` out of `document`, as TOML under a header of its own.
pub(super) fn take_text(document: &mut toml::Table, path: &str) -> Option<String> {
    let keys = Key::parse(path).ok()?;
    let (last, parents) = keys.split_last()?;
    let mut table = document;
    for key in parents {
        table = table.get_mut(key.get())?.as_table_mut()?;
    }
    let item = table.remove(last.get())?;
    let nested = keys.iter().rev().fold(item, |inner, key| {
        toml::Table::from_iter([(key.get().to_owned(), inner)]).into()
    });
    Some(toml::to_string(&nested).expect("a table read from TOML is TOML"))
}

/// A string that parses as a reference to a secret store.
pub(super) fn is_reference(item: &Item) -> bool {
    item.as_str()
        .is_some_and(|text| SecretRef::parse(text).is_ok())
}

/// The table at `key` of `table`; what is there in place of one is redacted. A
/// table is asked, not its `Item`, which adds the key it is asked for.
fn table_at<'a>(table: &'a mut dyn TableLike, key: &str) -> Option<&'a mut dyn TableLike> {
    as_table(table.get_mut(key)?)
}

/// The tables in the one at `key`.
fn entries<'a>(
    table: &'a mut dyn TableLike,
    key: &str,
) -> impl Iterator<Item = &'a mut dyn TableLike> {
    let named = table_at(table, key).into_iter();
    named.flat_map(|named| named.iter_mut().filter_map(|(_, entry)| as_table(entry)))
}

fn as_table(item: &mut Item) -> Option<&mut dyn TableLike> {
    if !item.is_table_like() {
        redact(item);
    }
    item.as_table_like_mut()
}

fn redact_key(table: &mut dyn TableLike, key: &str) {
    if let Some(item) = table.get_mut(key) {
        redact(item);
    }
}

fn redact(item: &mut Item) {
    if is_reference(item) {
        return;
    }
    let mut redacted = Value::from(REDACTED);
    if let Some(value) = item.as_value() {
        *redacted.decor_mut() = value.decor().clone();
    }
    *item = Item::Value(redacted);
}

/// Every `user:password@host` below `table`, whatever its key is.
fn redact_user_info(table: &mut dyn TableLike) {
    for (_, item) in table.iter_mut() {
        match item {
            Item::None => {}
            Item::Value(value) => redact_urls(value),
            Item::Table(below) => redact_user_info(below),
            Item::ArrayOfTables(tables) => {
                tables.iter_mut().for_each(|below| redact_user_info(below))
            }
        }
    }
}

fn redact_urls(value: &mut Value) {
    if let Some(url) = value.as_str().and_then(without_user_info) {
        let decor = value.decor().clone();
        *value = Value::from(url);
        *value.decor_mut() = decor;
    } else if let Some(values) = value.as_array_mut() {
        values.iter_mut().for_each(redact_urls);
    } else if let Some(table) = value.as_inline_table_mut() {
        table.iter_mut().for_each(|(_, value)| redact_urls(value));
    }
}

/// `text` with what stands before its last `@` redacted; `None` for one that
/// has none, or no `:` before it, and for a secret reference. It is no parser of
/// URLs: where a mistyped one hides its password is not to be told, so an `@` in
/// a path hides the host.
fn without_user_info(text: &str) -> Option<String> {
    if SecretRef::parse(text).is_ok() {
        return None;
    }
    let (before, host) = text.rsplit_once('@')?;
    let scheme = before.find("://").map_or("", |end| &before[..end + 3]);
    before
        .contains(':')
        .then(|| format!("{scheme}{REDACTED}@{host}"))
}

/// `path`, or the tables below it where it has no header of its own.
fn name_sections(path: String, table: &Table, out: &mut Vec<String>) {
    if !table.is_implicit() || !table.iter().all(|(_, item)| item.is_table()) {
        out.push(path);
        return;
    }
    for (name, item) in table.iter() {
        if let Some(below) = item.as_table() {
            let name = Key::new(name);
            name_sections(format!("{path}.{}", name.display_repr()), below, out);
        }
    }
}

fn leaves(prefix: &str, table: &dyn TableLike, out: &mut Vec<String>) {
    for (key, item) in table.iter() {
        let key = Key::new(key).display_repr().into_owned();
        let path = if prefix.is_empty() {
            key
        } else {
            format!("{prefix}.{key}")
        };
        match item.as_table_like() {
            Some(inner) => leaves(&path, inner, out),
            None => out.push(path),
        }
    }
}

fn table_json(table: &dyn TableLike) -> Json {
    Json::Object(
        table
            .iter()
            .map(|(key, item)| (key.to_owned(), item_json(item)))
            .collect::<Map<_, _>>(),
    )
}

fn item_json(item: &Item) -> Json {
    match item {
        Item::None => Json::Null,
        Item::Value(value) => value_json(value),
        Item::Table(table) => table_json(table),
        Item::ArrayOfTables(tables) => Json::Array(
            tables
                .iter()
                .map(|table| table_json(table as &dyn TableLike))
                .collect(),
        ),
    }
}

fn value_json(value: &Value) -> Json {
    match value {
        Value::String(text) => Json::from(text.value().as_str()),
        Value::Integer(number) => Json::from(*number.value()),
        Value::Float(number) => Json::from(*number.value()),
        Value::Boolean(flag) => Json::from(*flag.value()),
        Value::Datetime(datetime) => Json::from(datetime.value().to_string()),
        Value::Array(values) => Json::Array(values.iter().map(value_json).collect()),
        Value::InlineTable(table) => table_json(table),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "# my settings\n[core]\nlog_level = \"debug\"\n\n\
        [aws.session_cache]\nduration = 3600 # an hour\n\n\
        [auth.svc]\nkind = \"oauth\"\ngrant_type = \"client_credentials\"\n\
        token_url = \"https://as/token\"\nclient_id = \"id\"\n\
        client_secret = \"hunter2-literal\" # keep\n\n\
        [auth.gh]\nkind = \"token\"\ntoken = \"op://Agent/gh/credential\"\n\n\
        [api.gh]\nbase_url = \"https://api.github.com\"\nheaders = { Accept = \"application/json\" }\n\n\
        [db.app]\nengine = \"postgres\"\npassword = \"plain\"\n";

    fn saved() -> Saved {
        Saved::parse(FILE).unwrap()
    }

    #[test]
    fn the_units_are_the_fixed_tables_and_each_named_entry() {
        assert_eq!(
            saved().units(),
            ["core", "aws", "auth.svc", "auth.gh", "api.gh", "db.app"]
        );
        assert_eq!(saved().keys("aws"), ["session_cache.duration"]);
        assert_eq!(saved().keys("api.gh"), ["base_url", "headers.Accept"]);
        assert!(saved().keys("api.none").is_empty());
    }

    #[test]
    fn mcp_tokens_are_redacted_before_the_configuration_is_validated() {
        let mut saved = Saved::parse(
            r#"
[mcp]
token = "PRIVATE_SHARED"
[mcp.clients.reader]
token = "PRIVATE_READER"
[mcp.clients.catalog]
token = "op://Agent/catalog/credential"
"#,
        )
        .unwrap();
        saved.redact();
        assert!(!saved.text().contains("PRIVATE_"));
        assert!(saved.text().contains("op://Agent/catalog/credential"));

        const NO_TOKEN: &str = "[mcp]\ntools = [\"kurama_status\"]\n[mcp.clients.reader]\n";
        let mut saved = Saved::parse(NO_TOKEN).unwrap();
        saved.redact();
        assert_eq!(saved.text(), NO_TOKEN);
    }

    #[test]
    fn a_table_is_taken_once_as_plain_toml() {
        let text = "[api.'a b']\n# 1\nheaders = [\n  1,\n]\n[api.'a b'.agent]\nrules = 2\n";
        let mut document = toml::from_str(text).unwrap();
        let mut take = |path: &str| take_text(&mut document, path);
        let agent = take("api.'a b'.agent").unwrap();
        assert_eq!(agent, "[api.\"a b\".agent]\nrules = 2\n");
        assert_eq!(take("api.'a b'").unwrap(), "[api.\"a b\"]\nheaders = [1]\n");
        assert_eq!(take("api.'a b'"), None);
    }

    #[test]
    fn a_fixed_table_without_a_header_is_named_by_the_tables_below_it() {
        let sections = |text: &str| Saved::parse(text).unwrap().sections();
        assert_eq!(
            sections("[agent.step_functions]\nuid = 501\n[api.gh]\n"),
            ["agent.step_functions", "api.gh"]
        );
        assert_eq!(
            sections("[mcp.clients.\"a.b\"]\ntools = []\n[mcp.clients.reader]\ntools = []\n"),
            ["mcp.clients.\"a.b\"", "mcp.clients.reader"]
        );
        for whole in [
            "[agent]\n[agent.step_functions]\n",
            "[agent]\nstep_functions.uid = 501\n",
        ] {
            assert_eq!(sections(whole), ["agent"], "{whole}");
        }
    }

    #[test]
    fn literal_secrets_are_redacted_in_place() {
        let mut saved = saved();
        saved.redact();
        let text = saved.text();
        assert!(!text.contains("hunter2-literal"), "{text}");
        assert!(!text.contains("\"plain\""), "{text}");
        assert!(
            text.contains("client_secret = \"<redacted>\" # keep\n"),
            "{text}"
        );
        assert!(text.contains("token = \"op://Agent/gh/credential\""));
        assert!(text.starts_with("# my settings\n[core]\n"), "{text}");
        assert_eq!(
            saved.json_of("auth.svc.client_secret"),
            Some(Json::from(REDACTED))
        );
    }

    /// The file is one kurama refuses, which is when somebody looks at it.
    #[test]
    fn a_password_in_a_url_and_a_credential_header_are_redacted() {
        let mut saved = Saved::parse(
            "[aws]\nsts_proxy = \"http://me:hunter2@proxy.corp:3128\" # the proxy\n\
             [auth.svc]\ntoken_url = \"https://id:hunter2@as.example/token\"\n\
             [api.gh]\nbase_url = \"https://api.github.com/a\"\n\
             headers = { Accept = \"application/json\", Authorization = \"Bearer hunter2\", X-Key = \"hunter2\" }\n\
             [api.bad]\nheaders = [\"Authorization: Bearer hunter2\"]\n\
             [auth.key]\nheader = \"x-key\"\ntoken = \"op://Agent/me@example.com/key\"\nusername = \"me@example.com/token\"\n\
             [data.lake]\nsources = [{ location = \"https://u:hunter2@x.example/y\" }]\n\
             typos = [\"http://http://me:hunter2@h\", \"me:hunter2@h\", \"https:/me:hunter2@h\", \"http://me:hun/ter#hunter2@h\"]\n",
        )
        .unwrap();
        saved.redact();
        let text = saved.text();
        assert!(!text.contains("hunter2"), "{text}");
        for kept in [
            "sts_proxy = \"http://<redacted>@proxy.corp:3128\" # the proxy",
            "token_url = \"https://<redacted>@as.example/token\"",
            "base_url = \"https://api.github.com/a\"",
            "Accept = \"application/json\", Authorization = \"<redacted>\", X-Key = \"<redacted>\"",
            "[api.bad]\nheaders = \"<redacted>\"",
            "username = \"me@example.com/token\"",
            "token = \"op://Agent/me@example.com/key\"",
        ] {
            assert!(text.contains(kept), "{kept}: {text}");
        }
    }

    /// Every value of `[auth.<name>.env]` is a secret of its own: a literal
    /// is redacted by its variable, a reference is kept, and a literal written
    /// in place of the table is redacted whole.
    #[test]
    fn every_value_of_a_secrets_table_is_a_secret() {
        let mut saved = Saved::parse(
            "[auth.site]\nkind = \"secrets\"\n[auth.site.env]\nSITE_USER = \"op://Agent/site/username\"\n\
             SITE_PASS = \"hunter2-literal\" # keep\n[auth.flat]\nkind = \"secrets\"\nenv = \"plain-literal\"\n",
        )
        .unwrap();
        saved.redact();
        let text = saved.text();
        assert!(
            !text.contains("hunter2-literal") && !text.contains("plain-literal"),
            "{text}"
        );
        assert!(text.contains("SITE_PASS = \"<redacted>\" # keep"), "{text}");
        assert!(
            text.contains("SITE_USER = \"op://Agent/site/username\""),
            "{text}"
        );
    }

    /// A number or a table where a reference belongs is not a reference
    /// either: it is redacted like a string.
    #[test]
    fn a_secret_key_holding_no_reference_is_a_literal_whatever_its_type() {
        let mut saved = Saved::parse(
            "[auth.n]\ntoken = 987654321\n[auth.t]\ntoken = { a = \"b\" }\n\
             [auth.u]\ntoken = \"aws-secret://dev/x\"\n[db.p]\npassword = 12345678 # pin\n\
             [[auth.l]]\ntoken = \"987654321\"\n[mcp.clients]\nx = \"987654321\"\n",
        )
        .unwrap();
        saved.redact();
        let text = saved.text();
        assert!(
            !text.contains("987654321") && !text.contains("12345678"),
            "{text}"
        );
        assert!(text.contains("password = \"<redacted>\" # pin"), "{text}");
    }

    #[test]
    fn what_stands_in_place_of_a_table_that_holds_secrets_is_redacted() {
        for written in [
            "auth = \"987654321\"\n",
            "mcp = 987654321\n",
            "[[auth]]\ntoken = \"987654321\"\n",
            "[[auth.x]]\ntoken = \"987654321\"\n",
            "[[db]]\npassword = \"987654321\"\n",
            "[[mcp]]\ntoken = \"987654321\"\n",
            "[mcp]\nclients = \"987654321\"\n",
            "[[mcp.clients]]\ntoken = \"987654321\"\n",
        ] {
            let mut saved = Saved::parse(written).unwrap();
            saved.redact();
            let text = saved.text();
            assert!(text.contains(REDACTED), "{text}");
            assert!(!text.contains("987654321"), "{text}");
        }
    }

    #[test]
    fn an_unredacted_file_prints_back_byte_for_byte() {
        assert_eq!(saved().text(), FILE);
    }

    #[test]
    fn a_path_prints_as_a_value_or_as_a_table_under_its_header() {
        let saved = saved();
        assert_eq!(
            saved.text_of("aws.session_cache.duration").unwrap(),
            "3600\n"
        );
        assert_eq!(
            saved.text_of("auth.gh").unwrap(),
            "[auth.gh]\nkind = \"token\"\ntoken = \"op://Agent/gh/credential\"\n"
        );
        assert_eq!(saved.text_of("auth.none"), None);
        assert_eq!(
            saved.json_of("api.gh").unwrap(),
            serde_json::json!({"base_url": "https://api.github.com", "headers": {"Accept": "application/json"}})
        );
    }

    #[test]
    fn a_syntax_error_names_the_line_and_not_its_text() {
        let error = Saved::parse("[auth.x]\ntoken = \"secret-in-a-broken-line\n")
            .err()
            .unwrap()
            .describe("the input");
        assert!(error.contains("the input line 2:"), "{error}");
        assert!(!error.contains("secret-in-a-broken-line"), "{error}");
    }

    #[test]
    fn a_value_outside_every_table_is_found() {
        let top = |text| Saved::parse(text).unwrap().has_top_level_values();
        assert!(top("auth.x.kind = \"token\"\n"));
        assert!(top("log = 1\n[core]\n"));
        assert!(!top(
            "[auth.x]\nkind = \"token\"\n[[data.w.sources]]\nname = \"a\"\n"
        ));
    }
}
