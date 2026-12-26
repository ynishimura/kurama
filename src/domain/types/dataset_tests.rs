use super::*;

#[test]
fn data_formats_accept_uppercase_extensions() {
    for path in [
        "ORDERS.CSV",
        "ORDERS.CSV.GZ",
        "EVENTS.NDJSON",
        "DATA.PARQUET",
    ] {
        let source: DataSource =
            serde_json::from_value(serde_json::json!({"name":"data", "path":path})).unwrap();
        assert!(source.inferred_format().is_ok(), "{path}");
    }
}

#[test]
fn data_one_file_has_a_table_name_of_its_own() {
    for (path, name) in [
        ("/tmp/orders.csv", Some("orders")),
        ("ORDERS.2026-08.CSV.GZ", Some("ORDERS.2026-08")),
        ("s3://bucket/logs/a b.ndjson.gz", Some("a b")),
        ("database.parquet", Some("database")),
        // It is that already, whatever the case.
        ("Data.csv", None),
        ("/tmp/.csv", None),
        ("orders-*.csv", None),
        ("2026/*/orders.csv", None),
        ("orders.txt", None),
        ("shop.sqlite3", Some("shop")),
        // DuckDB reads `system.t` as a table of its own.
        ("System.db", None),
        ("system.csv", Some("system")),
    ] {
        assert_eq!(own_table_name(path), name, "{path}");
    }
}

#[test]
fn data_a_table_is_settled_on_the_name_of_its_source() {
    let source = |name: &str, alias: Option<&str>| DataSource {
        alias: alias.map(Into::into),
        ..serde_json::from_value(serde_json::json!({"name": name, "path": "x.csv"})).unwrap()
    };
    let settle = |table: Option<&str>, sources: &[DataSource]| {
        let request = DataRequest::Preview(DataArgs {
            table: table.map(Into::into),
            ..Default::default()
        });
        let selected = request.selected_table(sources)?;
        Ok::<_, DataError>(selected.unwrap().to_string())
    };
    let file = [source("data", Some("orders"))];
    for (table, name) in [
        (None, "data"),
        (Some("DATA"), "data"),
        (Some("Orders"), "orders"),
    ] {
        assert_eq!(settle(table, &file).unwrap(), name, "{table:?}");
    }
    let shop = [source("Orders", None), source("customers", None)];
    assert_eq!(settle(Some("orders"), &shop).unwrap(), "Orders");
    assert_eq!(
        settle(Some("ordrs"), &shop).unwrap_err().to_string(),
        "no table \"ordrs\" in the sources; the tables are \"Orders\", \"customers\"; \
         did you mean \"Orders\"?"
    );
    let mut sqlite = source("app", None);
    sqlite.format = Some(DataFormat::Sqlite);
    sqlite.tables = vec!["t".into()];
    let only = [sqlite.clone()];
    for table in [None, Some("app.t"), Some("APP.T")] {
        assert_eq!(settle(table, &only).unwrap(), "app.t", "{table:?}");
    }
    // The name of the file is what is left out most.
    assert_eq!(
        settle(Some("t"), &only).unwrap_err().to_string(),
        "no table \"t\" in the sources; the tables are \"app\".\"t\"; did you mean \"app\".\"t\"?"
    );
    let with_a_file = [source("events", None), sqlite.clone()];
    sqlite.tables.clear();
    for sources in [&shop[..], &with_a_file, &[sqlite]] {
        assert!(matches!(
            settle(None, sources),
            Err(DataError::Invalid(InvalidInput::TableRequired))
        ));
    }
}

#[test]
fn data_formats_reject_unsupported_extensions_and_use_explicit_format() {
    for path in ["/etc/hosts", "orders.txt", "data.json", "orders.CSV.zip"] {
        let mut source: DataSource =
            serde_json::from_value(serde_json::json!({"name":"data", "path":path})).unwrap();
        assert!(
            matches!(
                source.inferred_format(),
                Err(DataError::Invalid(InvalidInput::UnsupportedFormat { is_json }))
                    if is_json == (path == "data.json")
            ),
            "{path}"
        );
        source.format = Some(DataFormat::Csv);
        assert!(
            matches!(source.inferred_format(), Ok(DataFormat::Csv)),
            "{path}"
        );
        source.path = "events.parquet".into();
        assert!(matches!(source.inferred_format(), Ok(DataFormat::Csv)));
    }
}

#[test]
fn data_size_schemas_document_the_runtime_integer_bound() {
    for schema in [
        serde_json::to_value(schemars::schema_for!(DataArgs)).unwrap(),
        serde_json::to_value(schemars::schema_for!(DataLimits)).unwrap(),
    ] {
        for field in ["memory_limit", "max_temp_directory_size"] {
            let description = schema["properties"][field]["description"]
                .as_str()
                .unwrap_or("");
            assert!(
                description.contains("1..=18446744073709551615"),
                "{field}: {description}"
            );
        }
    }
}

#[test]
fn data_schema_limits_require_positive_values_and_match_defaults() {
    let schema = serde_json::to_value(schemars::schema_for!(DataArgs)).unwrap();
    let defaults = serde_json::to_value(DataLimits::default()).unwrap();
    for (name, value) in defaults.as_object().unwrap() {
        let property = &schema["properties"][name];
        assert!(
            !property.is_null(),
            "default {name} cannot be set in a request"
        );
        if value.is_number() {
            assert_eq!(
                property["minimum"],
                if name == "max_result_bytes" { 2 } else { 1 },
                "{name}"
            );
        }
    }
}

#[test]
fn data_request_options_validate_all_operation_boundaries() {
    for operation in ["tables", "describe", "preview", "summary", "query"] {
        for (field, value) in [
            ("sql", serde_json::json!("SELECT 1")),
            ("file", serde_json::json!("query.sql")),
            ("explain", serde_json::json!(true)),
            ("export", serde_json::json!("out.csv")),
            ("table", serde_json::json!("data")),
            ("columns", serde_json::json!(["id"])),
        ] {
            let mut args = serde_json::json!({});
            if operation == "query" && field != "file" {
                args["sql"] = "SELECT 1".into();
            }
            args[field] = value;
            let request: DataRequest =
                serde_json::from_value(serde_json::json!({"operation":operation,"args":args}))
                    .unwrap();
            let expected = match field {
                "columns" => operation == "preview",
                "table" => matches!(operation, "describe" | "preview" | "summary"),
                _ => operation == "query",
            };
            assert_eq!(request.validate().is_ok(), expected, "{operation}: {field}");
        }
    }
}

#[test]
fn data_limits_validate_every_numeric_limit_and_size_unit() {
    let numeric = [
        "threads",
        "query_timeout_secs",
        "max_rows",
        "max_result_bytes",
        "max_source_objects",
        "max_source_bytes",
    ];
    let sizes = ["memory_limit", "max_temp_directory_size"];
    let defaults = serde_json::to_value(DataLimits::default()).unwrap();
    let covered = numeric
        .iter()
        .chain(sizes.iter())
        .copied()
        .chain(["allow_spill"])
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        defaults
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect::<std::collections::BTreeSet<_>>(),
        covered,
        "every limit needs a validation case when a field is added"
    );
    for allow_spill in [false, true] {
        assert!(
            DataLimits {
                allow_spill,
                ..Default::default()
            }
            .validate()
            .is_ok()
        );
    }
    for field in numeric {
        for number in [0, 1, 2] {
            let mut value = serde_json::to_value(DataLimits::default()).unwrap();
            value[field] = number.into();
            let limits: DataLimits = serde_json::from_value(value).unwrap();
            assert_eq!(
                limits.validate().is_ok(),
                number >= if field == "max_result_bytes" { 2 } else { 1 },
                "{field} = {number}"
            );
        }
    }
    for field in sizes {
        for (value, valid) in [
            ("1GB", true),
            ("2 mib", true),
            ("001 kb", true),
            ("1 B ", true),
            ("0GB", false),
            ("-1GB", false),
            ("1.5GB", false),
            ("GB", false),
            ("1", false),
            ("1XB", false),
            ("18446744073709551615GB", true),
            ("18446744073709551616GB", false),
        ] {
            let mut limits = serde_json::to_value(DataLimits::default()).unwrap();
            limits[field] = value.into();
            let limits: DataLimits = serde_json::from_value(limits).unwrap();
            assert_eq!(limits.validate().is_ok(), valid, "{field} = {value}");
        }
    }
}

#[test]
fn data_request_rejects_conflicting_options() {
    for args in [
        serde_json::json!({"sql":"SELECT 1", "file":"a.sql"}),
        serde_json::json!({"sql":"SELECT 1", "explain":true, "export":"out.csv"}),
        serde_json::json!({"sql":"SELECT 1", "aws_profile":"dev", "s3_source":"lake"}),
        serde_json::json!({}),
    ] {
        let request: DataRequest =
            serde_json::from_value(serde_json::json!({"operation":"query", "args":args})).unwrap();
        assert!(request.validate().is_err());
    }
}

#[test]
fn data_a_request_reads_a_list_of_inputs() {
    let args = |value| serde_json::from_value::<DataArgs>(value).map(|args| args.from);
    let several = args(serde_json::json!({"from": ["a.csv", "b.db"]}));
    assert_eq!(several.unwrap(), ["a.csv", "b.db"]);
    assert!(args(serde_json::json!({})).unwrap().is_empty());
    assert!(args(serde_json::json!({"from": "a.csv"})).is_err());
}

/// `shop.customers` is a file of that name, and a table of `shop.db`.
#[test]
fn data_a_name_of_two_tables_has_to_say_which() {
    let source = |value| serde_json::from_value::<DataSource>(value).unwrap();
    let csv = source(serde_json::json!({"name": "shop.Customers", "path": "shop.Customers.csv"}));
    let mut shop =
        source(serde_json::json!({"name": "shop", "path": "shop.db", "format": "sqlite"}));
    shop.tables = vec!["customers".into(), "orders".into()];
    let sources = [csv, shop];
    let settle = |table: &str| {
        let request = DataRequest::Summary(DataArgs {
            table: Some(table.into()),
            ..Default::default()
        });
        request.selected_table(&sources).map(Option::unwrap)
    };
    assert_eq!(
        settle("shop.customers").unwrap_err().to_string(),
        "more than one table is listed by this name; \
         write \"shop.Customers\" or \"shop\".\"customers\", with the quotes"
    );
    for (written, sqlite_file) in [
        ("\"shop.customers\"", None),
        ("\"shop\".\"customers\"", Some("shop")),
        ("shop.orders", Some("shop")),
    ] {
        let table = settle(written).unwrap();
        assert_eq!(table.sqlite_file.as_deref(), sqlite_file, "{written}");
    }
}
