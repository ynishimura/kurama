//! A result column's type as the engine declares it, with the layout of its
//! vector and its name in Arrow's notation, which `columns[].data_type` has
//! carried since results were read through Arrow.
use super::handles::{LogicalType, child_name, child_type};
use crate::domain::types::dataset::DataError;
use libduckdb_sys as ffi;
use std::fmt::{self, Write as _};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TimeUnit {
    Second,
    Millisecond,
    Microsecond,
    Nanosecond,
}

impl fmt::Display for TimeUnit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            TimeUnit::Second => "s",
            TimeUnit::Millisecond => "ms",
            TimeUnit::Microsecond => "µs",
            TimeUnit::Nanosecond => "ns",
        })
    }
}

/// The integer a decimal's unscaled value is stored as, which its width
/// decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DecimalStorage {
    Int16,
    Int32,
    Int64,
    Int128,
}

/// The integer an enum value's index is stored as, which the number of
/// values decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EnumIndex {
    UInt8,
    UInt16,
    UInt32,
}

/// What a column of bytes holds, which decides the metadata its name carries
/// below the top level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Bytes {
    /// BLOB, and BIT in the engine's own layout.
    Plain,
    Bignum,
    /// Well-known binary.
    Geometry,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum EngineType {
    Null,
    Boolean,
    Int8,
    Int16,
    Int32,
    Int64,
    UInt8,
    UInt16,
    UInt32,
    UInt64,
    HugeInt,
    UnsignedHugeInt,
    Float32,
    Float64,
    Decimal {
        width: u8,
        scale: u8,
        storage: DecimalStorage,
    },
    Text,
    Uuid,
    Bytes(Bytes),
    Date,
    /// `zoned` is TIME WITH TIME ZONE, which packs its offset below the time.
    Time {
        unit: TimeUnit,
        zoned: bool,
    },
    Timestamp {
        unit: TimeUnit,
        zoned: bool,
    },
    Interval,
    Enum {
        index: EnumIndex,
        values: Vec<String>,
    },
    List(Box<EngineType>),
    Array(Box<EngineType>, u64),
    Struct(Vec<(String, EngineType)>),
    Map(Box<EngineType>, Box<EngineType>),
    Union(Vec<(String, EngineType)>),
}

/// The only zone the engine has without its ICU extension, which is not
/// loaded: Arrow's name of a TIMESTAMP WITH TIME ZONE carries it.
const SESSION_TIME_ZONE: &str = "UTC";

impl EngineType {
    /// Read a logical type and the types below it.
    ///
    /// # Safety
    /// `ty` is a live logical type.
    pub(super) unsafe fn read(ty: ffi::duckdb_logical_type) -> Result<Self, DataError> {
        let unsupported = DataError::Engine("result schema");
        let child = |index| -> Result<EngineType, DataError> {
            let child = LogicalType(unsafe { child_type(ty, index) });
            if child.0.is_null() {
                return Err(DataError::Engine("result schema"));
            }
            unsafe { EngineType::read(child.0) }
        };
        let named = |count: u64| -> Result<Vec<(String, EngineType)>, DataError> {
            (0..count)
                .map(|index| Ok((unsafe { child_name(ty, index) }?, child(index)?)))
                .collect()
        };
        let timestamp = |unit, zoned| EngineType::Timestamp { unit, zoned };
        Ok(match unsafe { ffi::duckdb_get_type_id(ty) } {
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_SQLNULL => Self::Null,
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_BOOLEAN => Self::Boolean,
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_TINYINT => Self::Int8,
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_SMALLINT => Self::Int16,
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_INTEGER => Self::Int32,
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_BIGINT => Self::Int64,
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_UTINYINT => Self::UInt8,
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_USMALLINT => Self::UInt16,
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_UINTEGER => Self::UInt32,
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_UBIGINT => Self::UInt64,
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_HUGEINT => Self::HugeInt,
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_UHUGEINT => Self::UnsignedHugeInt,
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_FLOAT => Self::Float32,
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_DOUBLE => Self::Float64,
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_DECIMAL => Self::Decimal {
                width: unsafe { ffi::duckdb_decimal_width(ty) },
                scale: unsafe { ffi::duckdb_decimal_scale(ty) },
                storage: match unsafe { ffi::duckdb_decimal_internal_type(ty) } {
                    ffi::DUCKDB_TYPE_DUCKDB_TYPE_SMALLINT => DecimalStorage::Int16,
                    ffi::DUCKDB_TYPE_DUCKDB_TYPE_INTEGER => DecimalStorage::Int32,
                    ffi::DUCKDB_TYPE_DUCKDB_TYPE_BIGINT => DecimalStorage::Int64,
                    ffi::DUCKDB_TYPE_DUCKDB_TYPE_HUGEINT => DecimalStorage::Int128,
                    _ => return Err(unsupported),
                },
            },
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_VARCHAR => Self::Text,
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_UUID => Self::Uuid,
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_BLOB | ffi::DUCKDB_TYPE_DUCKDB_TYPE_BIT => {
                Self::Bytes(Bytes::Plain)
            }
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_BIGNUM => Self::Bytes(Bytes::Bignum),
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_GEOMETRY => Self::Bytes(Bytes::Geometry),
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_DATE => Self::Date,
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_TIME => Self::Time {
                unit: TimeUnit::Microsecond,
                zoned: false,
            },
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_TIME_TZ => Self::Time {
                unit: TimeUnit::Microsecond,
                zoned: true,
            },
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_TIME_NS => Self::Time {
                unit: TimeUnit::Nanosecond,
                zoned: false,
            },
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_TIMESTAMP => timestamp(TimeUnit::Microsecond, false),
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_TIMESTAMP_S => timestamp(TimeUnit::Second, false),
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_TIMESTAMP_MS => timestamp(TimeUnit::Millisecond, false),
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_TIMESTAMP_NS => timestamp(TimeUnit::Nanosecond, false),
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_TIMESTAMP_TZ => timestamp(TimeUnit::Microsecond, true),
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_TIMESTAMP_TZ_NS => timestamp(TimeUnit::Nanosecond, true),
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_INTERVAL => Self::Interval,
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_ENUM => Self::Enum {
                index: match unsafe { ffi::duckdb_enum_internal_type(ty) } {
                    ffi::DUCKDB_TYPE_DUCKDB_TYPE_UTINYINT => EnumIndex::UInt8,
                    ffi::DUCKDB_TYPE_DUCKDB_TYPE_USMALLINT => EnumIndex::UInt16,
                    ffi::DUCKDB_TYPE_DUCKDB_TYPE_UINTEGER => EnumIndex::UInt32,
                    _ => return Err(unsupported),
                },
                values: (0..u64::from(unsafe { ffi::duckdb_enum_dictionary_size(ty) }))
                    .map(|index| unsafe { child_name(ty, index) })
                    .collect::<Result<_, _>>()?,
            },
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_LIST => Self::List(Box::new(child(0)?)),
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_ARRAY => Self::Array(Box::new(child(0)?), unsafe {
                ffi::duckdb_array_type_array_size(ty)
            }),
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_STRUCT => {
                let mut fields = named(unsafe { ffi::duckdb_struct_type_child_count(ty) })?;
                // A tuple's fields have no names; the engine calls them by
                // their position wherever it has to name them.
                for (index, (name, _)) in fields.iter_mut().enumerate() {
                    if name.is_empty() {
                        *name = format!("element{}", index + 1);
                    }
                }
                Self::Struct(fields)
            }
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_MAP => Self::Map(Box::new(child(0)?), Box::new(child(1)?)),
            ffi::DUCKDB_TYPE_DUCKDB_TYPE_UNION => {
                Self::Union(named(unsafe { ffi::duckdb_union_type_member_count(ty) })?)
            }
            // VARIANT and whatever the engine adds next: no reader here knows
            // its vector.
            _ => return Err(unsupported),
        })
    }

    /// The name a column of this type has in `columns[].data_type`: Arrow's,
    /// except that an unsigned 128-bit integer keeps the engine's.
    pub(super) fn column_name(&self) -> String {
        match self {
            Self::UnsignedHugeInt => "UHUGEINT".into(),
            _ => self.to_string(),
        }
    }

    /// What follows this type where it is the type of a field: the Arrow
    /// field metadata the earlier reader attached, which Arrow's notation
    /// spells out for every field below the top level.
    fn field_metadata(&self) -> &'static str {
        match self {
            Self::UnsignedHugeInt => r#", metadata: {"kurama.duckdb.uhugeint": "true"}"#,
            Self::Bytes(Bytes::Bignum) => {
                r#", metadata: {"ARROW:extension:metadata": "{\"type_name\":\"bignum\",\"vendor_name\":\"DuckDB\"}", "ARROW:extension:name": "arrow.opaque"}"#
            }
            Self::Bytes(Bytes::Geometry) => {
                r#", metadata: {"ARROW:extension:metadata": "{}", "ARROW:extension:name": "geoarrow.wkb"}"#
            }
            _ => "",
        }
    }

    /// `"name": type` as Arrow writes a nullable field.
    fn write_field(&self, name: &str, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{name:?}: {self}{}", self.field_metadata())
    }
}

impl fmt::Display for EngineType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => f.write_str("Null"),
            Self::Boolean => f.write_str("Boolean"),
            Self::Int8 => f.write_str("Int8"),
            Self::Int16 => f.write_str("Int16"),
            Self::Int32 => f.write_str("Int32"),
            Self::Int64 => f.write_str("Int64"),
            Self::UInt8 => f.write_str("UInt8"),
            Self::UInt16 => f.write_str("UInt16"),
            Self::UInt32 => f.write_str("UInt32"),
            Self::UInt64 => f.write_str("UInt64"),
            Self::HugeInt | Self::UnsignedHugeInt => f.write_str("Decimal128(38, 0)"),
            Self::Float32 => f.write_str("Float32"),
            Self::Float64 => f.write_str("Float64"),
            Self::Decimal {
                width,
                scale,
                storage: _,
            } => write!(f, "Decimal128({width}, {scale})"),
            Self::Text | Self::Uuid => f.write_str("Utf8"),
            Self::Bytes(_) => f.write_str("Binary"),
            Self::Date => f.write_str("Date32"),
            Self::Time { unit, zoned: _ } => write!(f, "Time64({unit})"),
            Self::Timestamp { unit, zoned: false } => write!(f, "Timestamp({unit})"),
            Self::Timestamp { unit, zoned: true } => {
                write!(f, "Timestamp({unit}, {SESSION_TIME_ZONE:?})")
            }
            Self::Interval => f.write_str("Interval(MonthDayNano)"),
            Self::Enum { index, values: _ } => {
                let index = match index {
                    EnumIndex::UInt8 => "UInt8",
                    EnumIndex::UInt16 => "UInt16",
                    EnumIndex::UInt32 => "UInt32",
                };
                write!(f, "Dictionary({index}, Utf8)")
            }
            // The engine names a list's element `l` and an array's nothing.
            Self::List(element) => {
                write!(f, "List({element}, field: 'l'{})", element.field_metadata())
            }
            Self::Array(element, size) => write!(
                f,
                "FixedSizeList({size} x {element}, field: ''{})",
                element.field_metadata()
            ),
            Self::Struct(fields) => {
                f.write_str("Struct(")?;
                for (index, (name, field)) in fields.iter().enumerate() {
                    if index > 0 {
                        f.write_str(", ")?;
                    }
                    field.write_field(name, f)?;
                }
                f.write_char(')')
            }
            Self::Map(key, value) => {
                write!(
                    f,
                    "Map(\"entries\": non-null Struct(\"key\": non-null {key}{}, ",
                    key.field_metadata()
                )?;
                value.write_field("value", f)?;
                f.write_str("), unsorted)")
            }
            Self::Union(members) => {
                f.write_str("Union(Sparse")?;
                for (index, (name, member)) in members.iter().enumerate() {
                    write!(f, ", {index}: (")?;
                    member.write_field(name, f)?;
                    f.write_char(')')?;
                }
                f.write_char(')')
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The notation is Arrow's, down to the element names the engine gives
    /// and the metadata of a field below the top level. Every engine type is
    /// spelled against the pinned document in `engine_types_tests.rs`; this
    /// is the shape of the rule.
    #[test]
    fn data_result_type_names_are_arrows_notation() {
        let nested = EngineType::Struct(vec![
            ("a b".into(), EngineType::List(Box::new(EngineType::Int32))),
            (
                "q \"x\"".into(),
                EngineType::Map(
                    Box::new(EngineType::Text),
                    Box::new(EngineType::UnsignedHugeInt),
                ),
            ),
            (
                "t".into(),
                EngineType::Array(
                    Box::new(EngineType::Timestamp {
                        unit: TimeUnit::Microsecond,
                        zoned: true,
                    }),
                    3,
                ),
            ),
        ]);
        assert_eq!(
            nested.column_name(),
            "Struct(\"a b\": List(Int32, field: 'l'), \
             \"q \\\"x\\\"\": Map(\"entries\": non-null Struct(\"key\": non-null Utf8, \
             \"value\": Decimal128(38, 0), metadata: {\"kurama.duckdb.uhugeint\": \"true\"}), unsorted), \
             \"t\": FixedSizeList(3 x Timestamp(µs, \"UTC\"), field: ''))"
        );
        assert_eq!(EngineType::UnsignedHugeInt.column_name(), "UHUGEINT");
        assert_eq!(EngineType::HugeInt.column_name(), "Decimal128(38, 0)");
        assert_eq!(
            EngineType::Union(vec![
                ("n".into(), EngineType::Int16),
                ("b".into(), EngineType::Bytes(Bytes::Bignum)),
            ])
            .column_name(),
            "Union(Sparse, 0: (\"n\": Int16), 1: (\"b\": Binary, metadata: \
             {\"ARROW:extension:metadata\": \"{\\\"type_name\\\":\\\"bignum\\\",\\\"vendor_name\\\":\\\"DuckDB\\\"}\", \
             \"ARROW:extension:name\": \"arrow.opaque\"}))"
        );
    }
}
