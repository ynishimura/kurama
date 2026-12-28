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
        schema_chars: ASK.schema_chars,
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
        "in a comment on the first line",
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

/// DuckDB writes the keys of a JSON object into the type of its column.
#[test]
fn ask_prompt_leaves_out_the_fields_of_a_type_that_are_data() {
    let dialect = Dialect::new(SqlEngine::DuckDb, None, None);
    let written = |keys: usize| {
        let field = |n| format!("\"user-{n}, x@example.com\" STRUCT(id BIGINT)");
        let fields: Vec<_> = (0..keys).map(field).collect();
        let data_type = format!("STRUCT({})[]", fields.join(", "));
        let columns = [column("by_user", &data_type, None)];
        let name = "data".into();
        let table = AskedTable {
            name,
            columns: &columns,
        };
        sql_prompt(&question(&dialect, vec![table])).text
    };
    assert!(written(50).contains("STRUCT(\"user-0, x@example.com\" STRUCT(id BIGINT), "));
    let text = written(51);
    let left = "data(by_user STRUCT(many fields, which I leave out)[])\n";
    assert!(text.contains(left), "{text}");
    assert!(!text.contains("example.com"), "{text}");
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
    let value = |n: usize| {
        if n.is_multiple_of(2) {
            json!(n)
        } else {
            json!(true)
        }
    };
    let fields = (0..2000).map(|n| (format!("field_{n:04}"), value(n)));
    let shape = JsonShape::from_value(&serde_json::Value::Object(fields.collect()));
    let asked = JqQuestion {
        question: "x",
        failed: None,
        shape: &shape,
        schema_chars: ASK.schema_chars,
    };
    let Prompt { text, contents } = jq_prompt(&asked);
    assert!(text.len() < ASK.schema_chars + 2000);
    assert!(text.contains("more paths."), "{text}");
    assert_eq!(contents, "952 paths: the names of fields and their types");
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
        "items": [
            {"id": 7, "e-mail": "hana@example.com", "tags": [], "note": null, "of": null},
            {"id": 8, "e-mail": null, "tags": ["vip"], "note": null, "of": {"x": 1.5}},
        ],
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
        schema_chars: ASK.schema_chars,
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
    // A local model writes `sort_by(-.updated_at)` else.
    assert!(text.contains("sort_by(...) | reverse"), "{text}");
    assert!(!text.contains("hana") && !text.contains("vip"), "{text}");
    assert_eq!(contents, "13 paths: the names of fields and their types");
    // The first item of a response that is a list.
    let shape = JsonShape::from_value(&json!([{"id": 1}]));
    let asked = JqQuestion {
        question: "",
        failed: None,
        shape: &shape,
        schema_chars: ASK.schema_chars,
    };
    let text = jq_prompt(&asked).text;
    assert!(
        text.ends_with("\n.  array\n.[]  object\n.[].id  integer\n"),
        "{text}"
    );
}

/// Of a server's text there is what the statement has and what servers write
/// themselves, and of an error that a row caused only the code.
#[test]
fn ask_prompt_has_the_error_without_what_it_repeats_of_a_row() {
    let statement = "SELECT \"amout\", id::int, app FROM Orders o, docs WHERE docs MATCH o.note";
    let kept = |text: &str| text.to_owned();
    let code_only = |code: &str| format!("SQLSTATE {code} ({WITHHELD})");
    for (code, message, described) in [
        // What the statement did wrong is said in full.
        ("1", "no such column: amout", kept("no such column: amout")),
        (
            "1",
            "near \"orders\": syntax error",
            kept("near \"orders\": syntax error"),
        ),
        (
            "42703",
            "column \"amout\" does not exist",
            kept("SQLSTATE 42703: column \"amout\" does not exist"),
        ),
        (
            "42703",
            "column o.amout does not exist",
            kept("SQLSTATE 42703: column o.amout does not exist"),
        ),
        (
            "42883",
            "operator does not exist: text = integer",
            kept("SQLSTATE 42883: operator does not exist: text = integer"),
        ),
        (
            "42S22",
            "Unknown column 'amout' in 'field list'",
            kept("SQLSTATE 42S22: Unknown column 'amout' in 'field list'"),
        ),
        (
            "42S02",
            "Table 'shopdb.docs' doesn't exist",
            kept("SQLSTATE 42S02: Table '….docs' doesn't exist"),
        ),
        // A value of a row, with quotes and without: `note` is `hanasecret:x`.
        ("1", "no such column: hanasecret", kept("no such column: …")),
        (
            "1",
            "bad JSON path: 'hana@example.com",
            kept("bad JSON path: '…"),
        ),
        (
            "42704",
            "role \"hana sato\" does not exist",
            kept("SQLSTATE 42704: role \"…\" does not exist"),
        ),
        // In another language the names are what is left of it.
        (
            "42703",
            "列\"amout\"は存在しません",
            kept("SQLSTATE 42703: …\"amout\"…"),
        ),
        (
            "42P01",
            "la relation « orders » n'existe pas",
            kept("SQLSTATE 42P01: … relation … orders …"),
        ),
        (
            "42883",
            "operator does not exist: integer @> text",
            kept("SQLSTATE 42883: operator does not exist: integer @> text"),
        ),
        // Any other can have a value anywhere in it.
        (
            "22023",
            "タイムゾーン\"hana\"は不明です",
            code_only("22023"),
        ),
        (
            "22P02",
            "invalid input syntax for type integer: \"hana\"",
            code_only("22P02"),
        ),
        (
            "54000",
            "requested character too large for encoding: 90312345",
            code_only("54000"),
        ),
        (
            "22021",
            "invalid byte sequence for encoding \"UTF8\": 0xe3 0x81",
            code_only("22021"),
        ),
        ("23514", "no credit for hana", code_only("23514")),
        ("U0001", "no credit for hana", code_only("U0001")),
        // `app` is a word of the statement, and the login too.
        (
            "42000",
            "SELECT command denied to user 'app'@'10.0.0.9' for table 'orders'",
            code_only("42000"),
        ),
        (
            "42000",
            "Access denied for user 'app'@'%' to database 'docs'",
            code_only("42000"),
        ),
    ] {
        assert_eq!(describe_rejection(code, message, statement), described);
    }
}

/// An object with many keys of one kind is a list by another name: its keys are
/// IDs, and one can be an address.
#[test]
fn ask_prompt_counts_the_keys_that_are_data() {
    let prompt = |body: serde_json::Value| {
        let shape = JsonShape::from_value(&body);
        jq_prompt(&JqQuestion {
            question: "x",
            failed: None,
            shape: &shape,
            schema_chars: ASK.schema_chars,
        })
    };
    let users = |count: usize| -> serde_json::Map<String, serde_json::Value> {
        let user = |n| match n % 7 {
            0 => json!(null),
            _ => json!({"name": "Hana", "age": n}),
        };
        let users = (0..count).map(|n| (format!("user-{n:06}@example.com"), user(n)));
        users.collect()
    };
    let mut many = users(ASK.object_keys + 1);
    many.insert("total".into(), json!(51));
    let Prompt { text, contents } = prompt(json!({"map": many, "next": null}));
    let (_, paths) = text.split_once("their types:\n\n").expect("the paths");
    assert_eq!(
        paths,
        ".  object\n\
         .map  object with 52 keys, which I leave out\n\
         .map[]  object\n\
         .map[].name  string\n\
         .map[].age  integer\n\
         .next  null\n"
    );
    assert_eq!(contents, "6 paths: the names of fields and their types");
    // As few keys as a record has are names, and so are those of a record of
    // many fields, whose values are of several kinds.
    let few = prompt(serde_json::Value::Object(users(ASK.object_keys))).text;
    assert!(few.contains("user-000001@example.com"), "{few}");
    let field = |n: usize| {
        (
            format!("field_{n}"),
            if n.is_multiple_of(2) {
                json!(n)
            } else {
                json!("x")
            },
        )
    };
    let record = prompt(serde_json::Value::Object((0..90).map(field).collect())).text;
    assert!(record.contains("\n.field_89  string\n"), "{record}");
}
