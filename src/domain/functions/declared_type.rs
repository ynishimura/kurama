//! What a column was declared as, from the name its engine gives the type.
//! Only the types whose values have an order a reader can name are told
//! apart; every other one is [`DeclaredType::Other`], so that a type nobody
//! thought of claims nothing.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclaredType {
    Text,
    Number,
    Boolean,
    /// A date, with or without a time of day. A time of day alone is not one:
    /// MySQL's holds durations too.
    Time,
    /// A duration, a list, an enum, JSON: their texts are not in the order of
    /// their values.
    Other,
    /// SQLite names no type for an expression.
    Nothing,
}

const TEXTS: [&str; 16] = [
    "text",
    "varchar",
    "char",
    "bpchar",
    "name",
    "utf8",
    "string",
    "nchar",
    "nvarchar",
    "character",
    "varying character",
    "native character",
    "clob",
    "tinytext",
    "mediumtext",
    "longtext",
];
const NUMBERS: [&str; 31] = [
    "int",
    "integer",
    "tinyint",
    "smallint",
    "mediumint",
    "bigint",
    "big int",
    "hugeint",
    "uhugeint",
    "int2",
    "int4",
    "int8",
    "int16",
    "int32",
    "int64",
    "uint8",
    "uint16",
    "uint32",
    "uint64",
    "year",
    "real",
    "float",
    "float4",
    "float8",
    "float32",
    "float64",
    "double",
    "double precision",
    "numeric",
    "decimal",
    "decimal128",
];
const TIMES: [&str; 5] = ["date", "date32", "datetime", "timestamp", "timestamptz"];

pub fn read_declared_type(data_type: Option<&str>) -> DeclaredType {
    let Some(data_type) = data_type else {
        return DeclaredType::Nothing;
    };
    let lower = data_type.to_lowercase();
    // `decimal(30,10)`, `Timestamp(µs, "UTC")`, `BIGINT UNSIGNED`.
    let name = lower.split('(').next().unwrap_or_default();
    let name = name.replace("unsigned", "");
    let name = name.trim();
    if TEXTS.contains(&name) {
        DeclaredType::Text
    } else if NUMBERS.contains(&name) {
        DeclaredType::Number
    } else if TIMES.contains(&name) {
        DeclaredType::Time
    } else if ["bool", "boolean"].contains(&name) {
        DeclaredType::Boolean
    } else {
        DeclaredType::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names PostgreSQL, MySQL, SQLite and DuckDB give them.
    #[test]
    fn read_declared_type_knows_the_names_of_each_engine() {
        for (declared, names) in [
            (
                DeclaredType::Text,
                &[
                    "TEXT",
                    "VARCHAR",
                    "BPCHAR",
                    "varchar(64)",
                    "VARYING CHARACTER(255)",
                    "Utf8",
                ][..],
            ),
            (
                DeclaredType::Number,
                &[
                    "INT8",
                    "NUMERIC",
                    "FLOAT8",
                    "BIGINT UNSIGNED",
                    "UNSIGNED BIG INT",
                    "decimal(30,10)",
                    "Decimal128(38, 0)",
                    "UInt16",
                    "DOUBLE PRECISION",
                    "YEAR",
                ],
            ),
            (
                DeclaredType::Time,
                &[
                    "DATE",
                    "TIMESTAMPTZ",
                    "DATETIME",
                    "Date32",
                    "Timestamp(µs, \"UTC\")",
                ],
            ),
            (DeclaredType::Boolean, &["BOOL", "BOOLEAN", "Boolean"]),
            (
                DeclaredType::Other,
                &[
                    "TIME",
                    "Time64(µs)",
                    "INTERVAL",
                    "Interval(MonthDayNano)",
                    "INT4[]",
                    "TEXT[]",
                    "List(Int64, field: 'l')",
                    "Dictionary(UInt8, Utf8)",
                    "ENUM",
                    "UUID",
                    "JSON",
                    "MONEY",
                    "",
                ],
            ),
        ] {
            for name in names {
                assert_eq!(read_declared_type(Some(name)), declared, "{name}");
            }
        }
        assert_eq!(read_declared_type(None), DeclaredType::Nothing);
    }
}
