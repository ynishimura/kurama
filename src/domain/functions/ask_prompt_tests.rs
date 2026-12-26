use serde_json::json;

use super::*;

fn column(name: &str, data_type: &str, note: Option<&str>) -> AskedColumn {
    AskedColumn {
        name: name.into(),
        data_type: Some(data_type.into()),
        note: note.map(Into::into),
    }
}

fn postgres() -> Dialect {
    let version = "17.2 (Debian 17.2-1.pgdg120+1)";
    Dialect::new(SqlEngine::Postgresql, Some(version), None)
}

fn question<'a>(dialect: &'a Dialect, tables: Vec<AskedTable<'a>>) -> SqlQuestion<'a> {
    SqlQuestion {
        question: "What does each customer owe?",
        failed: None,
        dialect,
        max_rows: 1000,
        tables,
        more_tables: false,
    }
}

#[test]
fn ask_prompt_has_the_engine_the_tables_and_the_limits() {
    let orders = [
        column("id", "INTEGER", Some("primary key")),
        column("Customer", "integer", Some("references customers.id")),
        column("sum of", "numeric(10,2)", None),
    ];
    let (dialect, empty) = (postgres(), []);
    let tables = vec![
        AskedTable {
            name: "public.orders".into(),
            columns: &orders,
        },
        AskedTable {
            name: "public.customers".into(),
            columns: &empty,
        },
    ];
    let Prompt { text, contents } = sql_prompt(&question(&dialect, tables));
    for part in [
        "The question: What does each customer owe?\n",
        "The SQL is that of PostgreSQL 17.2.\n",
        "read-only",
        "at most 1000 rows",
        "\npublic.orders(id INTEGER primary key, \"Customer\" integer references customers.id, \"sum of\" numeric(10,2))\n",
        "only the name; ask for the columns of one you need: public.customers\n",
        "one ```sql code block",
        "I give no values",
    ] {
        assert!(text.contains(part), "{part:?} is not in\n{text}");
    }
    for absent in [
        "Debian",
        "There are more tables",
        "This statement failed",
        "TRY_CAST",
    ] {
        assert!(!text.contains(absent), "{absent:?} is in\n{text}");
    }
    assert_eq!(contents, "1 table, 3 columns, 1 more by name, no rows");
    assert!(is_prompt(&text));
}

#[test]
fn ask_prompt_of_a_failure_needs_no_words() {
    let failed = FailedCode {
        code: "SELECT amout\nFROM orders".into(),
        error: "no such column: amout".into(),
    };
    let dialect = Dialect::new(SqlEngine::Sqlite, Some("3.50.4"), Some("main"));
    let asked = SqlQuestion {
        question: " ",
        failed: Some(&failed),
        more_tables: true,
        ..question(&dialect, vec![])
    };
    let Prompt { text, contents } = sql_prompt(&asked);
    assert!(!text.contains("The question"), "{text}");
    let block = "correct it:\n\n```sql\nSELECT amout\nFROM orders\n```\n\nThe error: no such column: amout\n";
    assert!(text.contains(block), "{text}");
    assert!(text.contains("There are more tables"), "{text}");
    assert_eq!(contents, "0 tables, 0 columns, no rows");
}

/// Its characters are those of the tables and the paths, and what does not fit
/// is counted.
#[test]
fn ask_prompt_is_bounded() {
    let wide: Vec<_> = (0..1000)
        .map(|n| column(&format!("column_{n:03}"), "BIGINT", None))
        .collect();
    let dialect = Dialect::new(SqlEngine::DuckDb, Some("v2.0.1"), None);
    let table = |name: String| AskedTable {
        name,
        columns: &wide,
    };
    let tables = ["a", "b"].map(|name| table(name.repeat(9))).to_vec();
    let Prompt { text, contents } = sql_prompt(&question(&dialect, tables));
    assert!(text.contains("DuckDB 2.0.1"), "{text}");
    let lines = text.lines().filter(|line| line.contains("column_000"));
    let length: usize = lines.map(str::len).sum();
    assert!(
        (ASK.schema_chars - 40..ASK.schema_chars + 40).contains(&length),
        "{length}"
    );
    assert!(text.contains(", and 949 more columns)"), "{text}");
    assert_eq!(contents, "2 tables, 1051 columns, no rows");
    // Names are bounded too.
    let named = (0..30).map(|n| AskedTable {
        name: format!("{n:0999}"),
        columns: &[],
    });
    let Prompt { text, contents } = sql_prompt(&question(&dialect, named.collect()));
    assert!(text.contains("There are more tables"), "{text}");
    assert_eq!(contents, "0 tables, 0 columns, 20 more by name, no rows");
    // And so are the paths of a response.
    let fields = (0..2000).map(|n| (format!("field_{n:04}"), json!(1)));
    let shape = JsonShape::from_value(&serde_json::Value::Object(fields.collect()));
    let asked = JqQuestion {
        question: "x",
        failed: None,
        shape: &shape,
    };
    let Prompt { text, contents } = jq_prompt(&asked);
    assert!(text.len() < ASK.schema_chars + 2000);
    assert!(text.contains("more paths."), "{text}");
    assert_eq!(contents, "952 paths and types, no values");
}

#[test]
fn ask_prompt_names_a_table_as_its_engine_reads_it() {
    for (engine, schema, name, written) in [
        (
            SqlEngine::Postgresql,
            "public",
            "Orders",
            "public.\"Orders\"",
        ),
        (SqlEngine::AuroraDsql, "public", "orders", "public.orders"),
        (SqlEngine::Mysql, "main", "Orders", "Orders"),
        (SqlEngine::Mysql, "crm", "or`der", "crm.`or``der`"),
        (
            SqlEngine::Sqlite,
            "main",
            "sum \"of\"",
            "\"sum \"\"of\"\"\"",
        ),
        (SqlEngine::DuckDb, "", "2026", "\"2026\""),
        (SqlEngine::DuckDb, "shop", "売上", "shop.\"売上\""),
    ] {
        let dialect = Dialect::new(engine, None, Some("main"));
        assert_eq!(dialect.table_name(schema, name), written);
    }
    let mysql = Dialect::new(SqlEngine::Mysql, Some("8.4.3"), None);
    assert_eq!(mysql.name(), "MySQL 8.4.3");
    let dsql = Dialect::new(SqlEngine::AuroraDsql, Some("16.9"), None).name();
    assert!(dsql.contains("Aurora DSQL"), "{dsql}");
}

#[test]
fn ask_prompt_of_a_response_has_paths_and_no_value() {
    let body = json!({
        "total": 2,
        "items": [{"id": 7, "e-mail": "hana@example.com", "tags": ["vip"], "note": null, "of": {"x": 1.5}}],
        "none": [],
    });
    let shape = JsonShape::from_value(&body);
    let failed = FailedCode {
        code: ".items[].mail".into(),
        error: "an array cannot be indexed".into(),
    };
    let asked = JqQuestion {
        question: "全員のメールは?",
        failed: Some(&failed),
        shape: &shape,
    };
    let Prompt { text, contents } = jq_prompt(&asked);
    let (_, paths) = text.split_once("their types:\n\n").expect("the paths");
    assert_eq!(
        paths,
        ".  object\n\
         .total  integer\n\
         .items  array\n\
         .items[]  object\n\
         .items[].id  integer\n\
         .items[][\"e-mail\"]  string\n\
         .items[].tags  array\n\
         .items[].tags[]  string\n\
         .items[].note  null\n\
         .items[].of  object\n\
         .items[].of.x  number\n\
         .none  array\n\
         .none[]  any type\n"
    );
    assert!(text.contains("The question: 全員のメールは?\n"), "{text}");
    assert!(text.contains("```jq\n.items[].mail\n```\n\nThe error: an array cannot be indexed\n"));
    assert!(
        text.contains("jq 1.7, but without input, inputs, "),
        "{text}"
    );
    assert!(!text.contains("hana") && !text.contains("vip"), "{text}");
    assert_eq!(contents, "13 paths and types, no values");
    // The first item of a response that is a list.
    let shape = JsonShape::from_value(&json!([{"id": 1}]));
    let asked = JqQuestion {
        question: "",
        failed: None,
        shape: &shape,
    };
    let text = jq_prompt(&asked).text;
    assert!(
        text.ends_with("\n.  array\n.[]  object\n.[].id  integer\n"),
        "{text}"
    );
}

/// The value of a row and the name of a login are in quotes of the message.
#[test]
fn ask_prompt_has_the_error_without_what_it_repeats_of_a_row() {
    let statement = "SELECT \"amout\", id::int FROM Orders WHERE label = 'x'";
    for (code, message, described) in [
        (
            "42703",
            "column \"amout\" does not exist",
            "SQLSTATE 42703: column \"amout\" does not exist",
        ),
        ("1", "no such column: amout", "no such column: amout"),
        (
            "1",
            "near \"orders\": syntax error",
            "near \"orders\": syntax error",
        ),
        (
            "42S22",
            "Unknown column 'amout' in 'field list'",
            "SQLSTATE 42S22: Unknown column 'amout' in …",
        ),
        (
            "42S02",
            "Table 'shopdb.x' doesn't exist",
            "SQLSTATE 42S02: Table … doesn't exist",
        ),
        (
            "42000",
            "SELECT command denied to user 'app'@'10.0.0.9' for table 'orders'",
            "SQLSTATE 42000: SELECT command denied to user …",
        ),
        (
            "22P02",
            "invalid input syntax for type integer: \"hana@example.com\"",
            "SQLSTATE 22P02: invalid input syntax for type integer: …",
        ),
        // A value with quotes of its own, and one that is in the statement too.
        (
            "22P02",
            "invalid input syntax for type integer: \"\"hana\" x \"Sato\"\"",
            "SQLSTATE 22P02: invalid input syntax for type integer: …",
        ),
        (
            "22007",
            "invalid input syntax for type date: \"x\"hana\"x\"",
            "SQLSTATE 22007: invalid input syntax for type date: …",
        ),
        (
            "22012",
            "division by zero",
            "SQLSTATE 22012: division by zero",
        ),
        ("P0001", "no credit for hana", "SQLSTATE P0001"),
        ("45000", "no credit for hana", "SQLSTATE 45000"),
        // Cut to a length, it can end inside a value.
        ("1", "bad JSON path: 'hana", "bad JSON path: …"),
    ] {
        assert_eq!(describe_rejection(code, message, statement), described);
    }
}
