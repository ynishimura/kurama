//! Every engine type and the values at its edges, as `kurama data` spells
//! them. `tests/fixtures/data/engine_types.json` was written while results
//! were read through Arrow, and pins that spelling for the reader that
//! replaced it: the type names in `columns[].data_type` and the text of every
//! value. A row is pinned as the text it is printed as, for a parsed number of
//! many digits is rounded. Where the Arrow reader had no answer, the document holds what this
//! one gives: a zoned timestamp in UTC, a zoned time with its offset, the
//! engine's `infinity`, a year before -262143 or after 262142, the time
//! `24:00:00`, and `UHUGEINT` inside a nested type.

use super::{connection::Connection, result};
use crate::domain::types::dataset::DataLimits;
use serde_json::{Map, Value, json};
use std::sync::Arc;

const PINNED: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/data/engine_types.json"
);

/// Queries beyond `test_all_types()`: values whose text has a rule of its own
/// (floats, fractions of a second, signs of an interval), nesting, and the
/// vector shapes a plain literal does not produce.
const QUERIES: &[&str] = &[
    "SELECT unnest([0.0, 1.0, -1.5, 0.1, 1e15, 1e16, 1e17, 1e20, 1e21, 1.5e-5, 1e-5, 1e-7, 123456789.125, \
     0.30000000000000004, 5e-324, 1.7976931348623157e308, 'nan'::DOUBLE, 'inf'::DOUBLE, '-inf'::DOUBLE, -0.0]) AS d",
    "SELECT unnest([0.0, 1.0, 0.1, 1e7, 1e8, 16777216.0, 1e13, 1e14, 1e15, 1e16, 1.5e-5, 1e-5, 1e-6, 1e-7, \
     3.4028235e38, 1e-45, 'nan', 'inf', '-inf']::FLOAT[]) AS f",
    "SELECT (-1.5)::DECIMAL(4,1) AS a, 0.05::DECIMAL(9,4) AS b, (-0.000001)::DECIMAL(18,6) AS c, \
     1234567890123456789012345678.0123456789::DECIMAL(38,10) AS d, 0::DECIMAL(5,0) AS e, (-7)::DECIMAL(3,0) AS f, \
     0.5::DECIMAL(1,1) AS g, (-0.5)::DECIMAL(1,1) AS h, 0::DECIMAL(4,2) AS i",
    "SELECT 1::TINYINT AS a, (-2)::SMALLINT AS b, 3::INTEGER AS c, (-4)::BIGINT AS d, 5::UTINYINT AS e, \
     6::USMALLINT AS f, 7::UINTEGER AS g, 8::UBIGINT AS h, (-9)::HUGEINT AS i, 10::UHUGEINT AS j, true AS k, false AS l",
    "SELECT DATE '1969-12-31' AS a, DATE '2024-02-29' AS b, TIMESTAMP '2024-02-29 12:34:56.123456' AS c, \
     TIMESTAMP '1969-12-31 23:59:59.999999' AS d, TIMESTAMP '2024-01-01 00:00:00' AS e, \
     TIMESTAMP '2024-01-01 00:00:00.5' AS f, TIMESTAMP_S '2024-01-01 00:00:01' AS g, \
     TIMESTAMP_MS '2024-01-01 00:00:00.120' AS h, TIMESTAMP_NS '2024-01-01 00:00:00.123456789' AS i, \
     TIME '00:00:00' AS j, TIME '12:34:56.5' AS k, TIME '23:59:59.999999' AS l",
    "SELECT TIMESTAMPTZ '2024-02-29 12:34:56.123456+00' AS a",
    "SELECT TIMESTAMPTZ '2024-02-29 12:34:56.123456+00' AS a, [TIMESTAMPTZ '2024-07-01 00:00:00+09'] AS b, \
     {'t': TIMESTAMPTZ '2024-07-01 00:00:00+09'} AS c WHERE false",
    "SELECT NULL::TIMESTAMPTZ AS a, [NULL::TIMESTAMPTZ] AS b, 1 AS c",
    "SELECT [TIMESTAMPTZ '2024-07-01 00:00:00+09'] AS a",
    "SELECT 1 AS a, {'t': TIMESTAMPTZ '2024-07-01 00:00:00+09'} AS b",
    "SELECT TIMETZ '12:34:56+09' AS a, TIMETZ '01:02:03.5-03:30' AS b, [TIMETZ '23:59:59.999999+00'] AS c",
    "SELECT [b] AS a, {'b': b} AS b FROM (SELECT bignum FROM test_all_types()) t(b)",
    "SELECT [g] AS a, {'g': g} AS b FROM (SELECT geometry FROM test_all_types()) t(g)",
    "SELECT [1::UHUGEINT] AS a, MAP {1::UHUGEINT: 2::UHUGEINT} AS b, union_value(u := 3::UHUGEINT) AS c, \
     array_value(4::UHUGEINT, NULL) AS d, {'u': NULL::UHUGEINT} AS e, [[5::UHUGEINT]] AS f",
    "SELECT MAP {'k': b} AS a, union_value(b := b) AS b, array_value(b) AS c FROM (SELECT 7::BIGNUM AS b)",
    "SELECT [e] AS a, MAP {e: e} AS b FROM (SELECT medium_enum AS e FROM test_all_types() WHERE medium_enum IS NOT NULL)",
    "SELECT 'v69999'::big AS a, ['v0'::big, NULL] AS b, {'e': 'v65536'::big} AS c",
    "SELECT NULL::TIMESTAMPTZ_NS AS a, [NULL::TIMESTAMPTZ_NS] AS b, {'t': NULL::TIMESTAMPTZ_NS} AS c",
    "SELECT '12:34:56.123456789'::TIME_NS AS a, '00:00:00.000000001'::TIME_NS AS b, ['23:59:59.999999999'::TIME_NS] AS c",
    "SELECT 'infinity'::TIMESTAMP::TIMESTAMP_NS AS a, '-infinity'::TIMESTAMP::TIMESTAMP_NS AS b, \
     '-infinity'::TIMESTAMP::TIMESTAMP_S AS c, 'infinity'::TIMESTAMP::TIMESTAMP_MS AS d",
    "SELECT DATE '2000-02-29' AS a, DATE '2000-03-01' AS b, DATE '1900-02-28' AS c, DATE '1900-03-01' AS d, \
     DATE '2100-03-01' AS e, DATE '1970-03-01' AS f, TIMESTAMP '1900-03-01 00:00:00' AS g",
    "SELECT 1::VARIANT AS a",
    "SELECT {'a': [1, 2], 'b': 'x'}::VARIANT AS a, [1::VARIANT] AS b, NULL::VARIANT AS c",
    "SELECT 1::VARIANT AS a WHERE false",
    "SELECT 'POINT(1 2)'::GEOMETRY AS a, ['LINESTRING(0 0, 1 1)'::GEOMETRY] AS b, NULL::GEOMETRY AS c",
    "SELECT 12345678901234567890123456789012345678901234567890::BIGNUM AS a, (-1)::BIGNUM AS b, 0::BIGNUM AS c",
    "SELECT [[{'a': [MAP {'k': [1::UTINYINT]}]}]] AS a, [NULL::INTEGER[]] AS b, {'a': {'b': {'c': NULL::VARCHAR}}} AS c",
    "SELECT DATE 'infinity' AS a, DATE '-infinity' AS b, TIMESTAMP 'infinity' AS c, TIMESTAMP '-infinity' AS d, \
     DATE '0001-01-01' AS e, DATE '9999-12-31' AS f, DATE '0044-03-15 (BC)' AS g, TIMESTAMP '0001-01-01 00:00:00' AS h, \
     TIMESTAMP '9999-12-31 23:59:59.999999' AS i, DATE '-262143-01-01' AS j, DATE '262142-12-31' AS k, \
     DATE '262143-01-01' AS l, DATE '-262144-01-01' AS m",
    "SELECT INTERVAL 1 YEAR AS a, INTERVAL '1 year 2 months 3 days 04:05:06.789' AS b, INTERVAL (-1) DAY AS c, \
     INTERVAL 90 MINUTE AS d, INTERVAL '0.000001 seconds' AS e, INTERVAL 0 SECOND AS f, \
     INTERVAL '-1 month -1 day -1 second' AS g, INTERVAL '1 month -1 second' AS h, INTERVAL '-0.5 seconds' AS i, \
     INTERVAL '25 hours' AS j, INTERVAL '14 months' AS k",
    "SELECT '' AS a, 'short' AS b, 'exactly12byt' AS c, 'thirteen bytes' AS d, '日本語 and \"quotes\"' || chr(10) AS e, \
     repeat('x', 300) AS f",
    "SELECT '\\xAA\\x00\\xFF'::BLOB AS a, ''::BLOB AS b, repeat('b', 40)::BLOB AS c, '0101'::BIT AS d, \
     bitstring('1', 20) AS e, '00000000-0000-0000-0000-000000000001'::UUID AS f, \
     'ffffffff-ffff-ffff-ffff-ffffffffffff'::UUID AS g",
    "SELECT [1, NULL, 3] AS a, []::INTEGER[] AS b, NULL::INTEGER[] AS c, [[1], [2, 3], NULL, []] AS d, \
     {'a': 1, 'b': 'x', 'c': NULL} AS e, NULL::STRUCT(a INTEGER) AS f, MAP {'k1': 1, 'k2': NULL} AS g, \
     MAP {1: {'x': [1.5]}} AS h, [{'a': 1, 'u': 340282366920938463463374607431768211455::UHUGEINT}] AS i, \
     array_value(1, 2, 3) AS j, array_value([1], [2, 3]) AS k, NULL::MAP(VARCHAR, INTEGER) AS l, \
     MAP {}::MAP(VARCHAR, INTEGER) AS m",
    "SELECT {'d': DATE '2024-01-01', 'dec': 1.50::DECIMAL(5,2), 'f': 1.0::DOUBLE, 'b': true, 'blob': 'ab'::BLOB, \
     't': TIMESTAMP '2024-01-01 00:00:00', 'i': INTERVAL 1 DAY, 'h': (-1)::HUGEINT, 'r': 1.5::FLOAT} AS s",
    "SELECT ['00000000-0000-0000-0000-000000000001'::UUID] AS a, [1::HUGEINT] AS b, ['0101'::BIT] AS c, \
     [INTERVAL 1 DAY] AS d, [TIME '01:02:03'] AS e, [1.5::DECIMAL(4,1)] AS f, ['a'::BLOB] AS g, [true, NULL] AS h, \
     [1.5::FLOAT] AS i, [DATE '2024-01-01'] AS j, [TIMESTAMP '2024-01-01 00:00:00'] AS k, [1::UBIGINT] AS l, \
     ['x', NULL] AS m, [TIMESTAMP_NS '2024-01-01 00:00:00'] AS n, [TIMESTAMP_S '2024-01-01 00:00:00'] AS o, \
     [TIMESTAMP_MS '2024-01-01 00:00:00.5'] AS p, [(-1.5)::DOUBLE] AS q, [1::TINYINT] AS r, [1::USMALLINT] AS s, \
     [1::UINTEGER] AS t, [1::SMALLINT] AS u, [1::BIGINT] AS v",
    "SELECT u FROM (VALUES (union_value(a := 1)::UNION(a INTEGER, b VARCHAR)), \
     (union_value(b := 'x')::UNION(a INTEGER, b VARCHAR)), (NULL)) t(u)",
    "SELECT union_value(n := [1, 2]) AS a, union_value(s := {'x': 1.5}) AS b, [union_value(a := 1)] AS c",
    "SELECT 'sad'::mood AS a, ['ok'::mood, NULL] AS b, {'m': 'ok'::mood} AS c, NULL::mood AS d",
    "SELECT NULL AS a, [NULL, NULL] AS b, {'a': NULL} AS c",
    "SELECT 1::BIGINT AS a, 'x' AS b, [1] AS c WHERE false",
    "SELECT '{\"a\": 1}'::JSON AS a, ['1'::JSON] AS b, {'j': '[]'::JSON} AS c",
    "SELECT 42 AS a, 'constant' AS b, [1, 2] AS c, NULL::INTEGER AS d FROM range(3)",
    "SELECT i, i::VARCHAR || ' is a long enough string' AS s FROM range(20) t(i) WHERE i % 3 = 0",
    "SELECT l[2:3] AS a, l[5:] AS b, list_reverse(l) AS c FROM (SELECT [1, 2, 3, 4] AS l)",
    "SELECT a.s, b.i FROM (VALUES ('x'), ('y'), (NULL)) a(s), range(2) b(i) ORDER BY ALL",
    "SELECT unnest([[1, 2], [3], [], NULL]) AS l, unnest([{'a': 1}, {'a': NULL}, NULL, {'a': 4}]) AS s",
    "SELECT \"a b\", \"A\" FROM (SELECT 1 AS \"a b\", {'q \"x\"': 1, 'Y': [2]} AS \"A\")",
];

fn limits() -> DataLimits {
    DataLimits {
        max_rows: 10_000,
        ..DataLimits::default()
    }
}

fn read(connection: &Connection, sql: &str) -> Value {
    match result::collect(connection, sql, &limits()) {
        Ok(result) => json!({
            "columns": result.columns.iter().map(|column| json!([column.name, column.data_type])).collect::<Vec<_>>(),
            "rows": result.rows.iter().map(|row| serde_json::to_string(row).unwrap()).collect::<Vec<_>>(),
        }),
        Err(error) => json!({ "error": format!("{error:?}") }),
    }
}

/// One entry per query: its columns as `[name, data_type]` and its rows, or
/// the error it ends in.
fn spell_engine_types() -> Value {
    let connection = Connection::open(&[("threads", "1".into())], Arc::default()).unwrap();
    connection
        .execute(
            "CREATE TYPE mood AS ENUM ('sad', 'ok', 'happy')",
            "test type",
        )
        .unwrap();
    // Past 65,536 values an enum's index is four bytes wide.
    connection
        .execute(
            "CREATE TYPE big AS ENUM (SELECT 'v' || i::VARCHAR FROM range(70000) r(i))",
            "test type",
        )
        .unwrap();
    let mut document = Map::new();
    let names = read(
        &connection,
        "SELECT column_name FROM (DESCRIBE SELECT * FROM test_all_types())",
    );
    for name in names["rows"]
        .as_array()
        .expect("the columns of test_all_types")
    {
        let [name]: [String; 1] = serde_json::from_str(name.as_str().unwrap()).unwrap();
        let sql = format!("SELECT \"{name}\" FROM test_all_types()");
        document.insert(sql.clone(), read(&connection, &sql));
    }
    for sql in QUERIES {
        document.insert((*sql).to_string(), read(&connection, sql));
    }
    // Rows on both sides of the engine's 2048-row chunks, without pinning
    // thousands of them.
    let sql = "SELECT i, CASE WHEN i % 7 = 0 THEN NULL ELSE i::VARCHAR || ' is the row number' END AS s, \
               [i, NULL] AS l, {'i': i} AS t FROM range(4100) r(i)";
    let chunks = read(&connection, sql);
    let rows = chunks["rows"].as_array().unwrap();
    document.insert(
        sql.to_string(),
        json!({
            "columns": chunks["columns"],
            "row_count": rows.len(),
            "rows_2046_to_2049": rows[2046..2050],
            "rows_4094_to_4099": rows[4094..4100],
        }),
    );
    Value::Object(document)
}

#[test]
fn data_result_spells_every_engine_type_and_value_as_pinned() {
    let actual = spell_engine_types();
    if std::env::var_os("KURAMA_PIN_ENGINE_TYPES").is_some() {
        std::fs::write(
            PINNED,
            serde_json::to_string_pretty(&actual).unwrap() + "\n",
        )
        .unwrap();
    }
    let pinned: Value = serde_json::from_str(&std::fs::read_to_string(PINNED).unwrap()).unwrap();
    let pinned = pinned.as_object().unwrap();
    let actual = actual.as_object().unwrap();
    for (sql, expected) in pinned {
        assert_eq!(actual.get(sql), Some(expected), "{sql}");
    }
    assert_eq!(
        actual.keys().collect::<Vec<_>>(),
        pinned.keys().collect::<Vec<_>>(),
        "the queries read and the queries pinned"
    );
}
