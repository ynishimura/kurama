//! One value of a result, read from the engine's vector and written as JSON:
//! binary as base64, lists, structs, maps and unions in place, and the
//! numbers inside of one as strings. A number that is a cell of its own is
//! written by [`super::result`] from [`Cell::number`].
use super::engine_type::{DecimalStorage, EngineType, EnumIndex};
use super::handles::{Chunk, Column};
use super::value_text::{
    Decimal, Interval, Uuid, date_text, time_text, timestamp_text, zoned_time_text,
};
use base64::{display::Base64Display, engine::general_purpose::STANDARD};
use libduckdb_sys as ffi;
use serde::{
    Serialize, Serializer,
    ser::{Error as _, SerializeMap},
};
use std::ops::Range;

/// The rows of one fetched chunk. The engine flattens a chunk before handing
/// it out, so every vector below is read by row.
pub struct Rows<'a> {
    pub(super) chunk: &'a Chunk,
    pub(super) columns: &'a [Column],
}

impl Rows<'_> {
    pub fn len(&self) -> usize {
        // SAFETY: the chunk is live for as long as it is borrowed here.
        unsafe { ffi::duckdb_data_chunk_get_size(self.chunk.0) as usize }
    }

    pub(super) fn cells(&self, row: usize) -> impl Iterator<Item = Cell<'_>> {
        self.columns
            .iter()
            .enumerate()
            .map(move |(index, column)| Cell {
                // SAFETY: `index` is a column of the result this chunk belongs to.
                vector: unsafe { ffi::duckdb_data_chunk_get_vector(self.chunk.0, index as u64) },
                ty: &column.ty,
                row: row as u64,
            })
    }
}

/// A row of a vector. The vector lives as long as the chunk it came from,
/// which the lifetime borrows through `Rows`.
#[derive(Clone, Copy)]
pub(super) struct Cell<'a> {
    vector: ffi::duckdb_vector,
    ty: &'a EngineType,
    row: u64,
}

impl<'a> Cell<'a> {
    fn is_valid(&self) -> bool {
        // SAFETY: the validity mask, when there is one, has a bit per row of
        // the vector, and `row` is one of them.
        unsafe {
            let validity = ffi::duckdb_vector_get_validity(self.vector);
            validity.is_null()
                || (*validity.add((self.row / 64) as usize) >> (self.row % 64)) & 1 == 1
        }
    }

    pub(super) fn is_null(&self) -> bool {
        match self.ty {
            EngineType::Null => true,
            EngineType::Union(members) => self
                .union_member(members)
                .is_none_or(|member| member.is_null()),
            _ => !self.is_valid(),
        }
    }

    pub(super) fn is_nested(&self) -> bool {
        match self.ty {
            EngineType::List(_)
            | EngineType::Array(_, _)
            | EngineType::Struct(_)
            | EngineType::Map(_, _) => true,
            EngineType::Union(members) => self
                .union_member(members)
                .is_some_and(|member| member.is_nested()),
            _ => false,
        }
    }

    /// The digits of a cell that is a number and not NULL.
    pub(super) fn number(&self) -> Option<String> {
        if self.is_null() {
            return None;
        }
        // SAFETY: each arm reads the layout the engine documents for the type
        // the column declared, at a row the chunk or a parent's entry names.
        Some(unsafe {
            match self.ty {
                EngineType::Int8 => self.read::<i8>().to_string(),
                EngineType::Int16 => self.read::<i16>().to_string(),
                EngineType::Int32 => self.read::<i32>().to_string(),
                EngineType::Int64 => self.read::<i64>().to_string(),
                EngineType::UInt8 => self.read::<u8>().to_string(),
                EngineType::UInt16 => self.read::<u16>().to_string(),
                EngineType::UInt32 => self.read::<u32>().to_string(),
                EngineType::UInt64 => self.read::<u64>().to_string(),
                EngineType::HugeInt => (wide(self.halves()) as i128).to_string(),
                EngineType::UnsignedHugeInt => wide(self.halves()).to_string(),
                EngineType::Float32 => ryu::Buffer::new().format(self.read::<f32>()).to_owned(),
                EngineType::Float64 => ryu::Buffer::new().format(self.read::<f64>()).to_owned(),
                EngineType::Decimal {
                    width: _,
                    scale,
                    storage,
                } => {
                    let unscaled = match storage {
                        DecimalStorage::Int16 => i128::from(self.read::<i16>()),
                        DecimalStorage::Int32 => i128::from(self.read::<i32>()),
                        DecimalStorage::Int64 => i128::from(self.read::<i64>()),
                        DecimalStorage::Int128 => wide(self.halves()) as i128,
                    };
                    Decimal(unscaled, *scale).to_string()
                }
                EngineType::Union(members) => return self.union_member(members)?.number(),
                _ => return None,
            }
        })
    }

    /// # Safety
    /// The vector stores a `T` per row, which the type of the cell decides.
    unsafe fn read<T: Copy>(&self) -> T {
        unsafe {
            ffi::duckdb_vector_get_data(self.vector)
                .cast::<T>()
                .add(self.row as usize)
                .read_unaligned()
        }
    }

    /// # Safety
    /// The vector stores strings: a length, then twelve bytes inline or a
    /// four-byte prefix and a pointer.
    unsafe fn bytes(&self) -> &'a [u8] {
        const INLINE: usize = 12;
        unsafe {
            let entry = ffi::duckdb_vector_get_data(self.vector)
                .cast::<u8>()
                .add(self.row as usize * size_of::<ffi::duckdb_string_t>());
            let length = entry.cast::<u32>().read_unaligned() as usize;
            let data = if length <= INLINE {
                entry.add(4)
            } else {
                entry.add(8).cast::<*const u8>().read_unaligned()
            };
            std::slice::from_raw_parts(data, length)
        }
    }

    fn at(&self, vector: ffi::duckdb_vector, ty: &'a EngineType, row: u64) -> Cell<'a> {
        Cell { vector, ty, row }
    }

    /// The child vector of a list or a map, and the rows of it this row
    /// holds. `None` when the entry names rows the child does not have: a
    /// vector is trusted for its layout, not to stay inside itself.
    ///
    /// # Safety
    /// The vector is a list or a map.
    unsafe fn list_rows(&self) -> Option<(ffi::duckdb_vector, Range<u64>)> {
        unsafe {
            let rows = entry_rows(
                self.read::<ffi::duckdb_list_entry>(),
                ffi::duckdb_list_vector_get_size(self.vector),
            )?;
            Some((ffi::duckdb_list_vector_get_child(self.vector), rows))
        }
    }

    /// # Safety
    /// The vector is a struct or a union with a child at `index`.
    unsafe fn struct_child(&self, index: usize, ty: &'a EngineType) -> Cell<'a> {
        let child = unsafe { ffi::duckdb_struct_vector_get_child(self.vector, index as u64) };
        self.at(child, ty, self.row)
    }

    /// The member a union holds in this row: a union is a struct of a tag and
    /// one child per member. `None` for a NULL union.
    fn union_member(&self, members: &'a [(String, EngineType)]) -> Option<Cell<'a>> {
        if !self.is_valid() {
            return None;
        }
        // SAFETY: the cell is a union, whose first child is its tags.
        let tag = unsafe { self.struct_child(0, &EngineType::UInt8) };
        if !tag.is_valid() {
            return None;
        }
        let tag = usize::from(unsafe { tag.read::<u8>() });
        let (_, member) = members.get(tag)?;
        Some(unsafe { self.struct_child(tag + 1, member) })
    }

    /// The upper and the lower half of a 128-bit value.
    ///
    /// # Safety
    /// The cell is a HUGEINT, a UHUGEINT, a UUID or a decimal stored as one:
    /// two 64-bit halves, the lower one first.
    unsafe fn halves(&self) -> (u64, u64) {
        let value = unsafe { self.read::<ffi::duckdb_uhugeint>() };
        (value.upper, value.lower)
    }
}

impl Serialize for Cell<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.is_null() {
            return serializer.serialize_none();
        }
        // SAFETY: each arm reads the layout the engine documents for the type
        // the column declared, at a row the chunk or a parent's entry names.
        unsafe {
            match self.ty {
                EngineType::Null => serializer.serialize_none(),
                EngineType::Boolean => serializer.serialize_bool(self.read::<u8>() != 0),
                EngineType::Int8
                | EngineType::Int16
                | EngineType::Int32
                | EngineType::Int64
                | EngineType::UInt8
                | EngineType::UInt16
                | EngineType::UInt32
                | EngineType::UInt64
                | EngineType::HugeInt
                | EngineType::UnsignedHugeInt
                | EngineType::Float32
                | EngineType::Float64
                | EngineType::Decimal { .. } => self.number().serialize(serializer),
                EngineType::Text => serializer
                    .serialize_str(std::str::from_utf8(self.bytes()).map_err(S::Error::custom)?),
                EngineType::Uuid => {
                    let (upper, lower) = self.halves();
                    // The engine flips the top bit so that UUIDs sort as text does.
                    serializer.collect_str(&Uuid(upper ^ (1 << 63), lower))
                }
                EngineType::Bytes(_) => {
                    serializer.collect_str(&Base64Display::new(self.bytes(), &STANDARD))
                }
                EngineType::Date => serializer.serialize_str(&date_text(self.read::<i32>())),
                EngineType::Time {
                    unit: _,
                    zoned: true,
                } => serializer.serialize_str(&zoned_time_text(self.read::<u64>())),
                EngineType::Time { unit, zoned: false } => {
                    serializer.serialize_str(&time_text(self.read::<i64>(), *unit))
                }
                EngineType::Timestamp { unit, zoned } => {
                    serializer.serialize_str(&timestamp_text(self.read::<i64>(), *unit, *zoned))
                }
                EngineType::Interval => {
                    let interval = self.read::<ffi::duckdb_interval>();
                    serializer.collect_str(&Interval {
                        months: interval.months,
                        days: interval.days,
                        nanoseconds: interval.micros.wrapping_mul(1_000),
                    })
                }
                EngineType::Enum { index, values } => {
                    let index = match index {
                        EnumIndex::UInt8 => usize::from(self.read::<u8>()),
                        EnumIndex::UInt16 => usize::from(self.read::<u16>()),
                        EnumIndex::UInt32 => self.read::<u32>() as usize,
                    };
                    serializer.serialize_str(
                        values
                            .get(index)
                            .ok_or_else(|| S::Error::custom("enum value"))?,
                    )
                }
                EngineType::List(element) => {
                    let (child, rows) = self
                        .list_rows()
                        .ok_or_else(|| S::Error::custom("list entry"))?;
                    serializer.collect_seq(rows.map(|row| self.at(child, element, row)))
                }
                EngineType::Array(element, size) => {
                    let child = ffi::duckdb_array_vector_get_child(self.vector);
                    let first = self.row * size;
                    serializer
                        .collect_seq((first..first + size).map(|row| self.at(child, element, row)))
                }
                EngineType::Struct(fields) => {
                    let mut object = serializer.serialize_map(Some(fields.len()))?;
                    for (index, (name, field)) in fields.iter().enumerate() {
                        object.serialize_entry(name, &self.struct_child(index, field))?;
                    }
                    object.end()
                }
                EngineType::Map(key, value) => {
                    let (entries, rows) = self
                        .list_rows()
                        .ok_or_else(|| S::Error::custom("map entry"))?;
                    serializer.collect_seq(rows.map(|row| {
                        let entry = self.at(entries, self.ty, row);
                        MapEntry {
                            key: entry.struct_child(0, key),
                            value: entry.struct_child(1, value),
                        }
                    }))
                }
                EngineType::Union(members) => match self.union_member(members) {
                    Some(member) => member.serialize(serializer),
                    None => serializer.serialize_none(),
                },
            }
        }
    }
}

struct MapEntry<'a> {
    key: Cell<'a>,
    value: Cell<'a>,
}

impl Serialize for MapEntry<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut entry = serializer.serialize_map(Some(2))?;
        entry.serialize_entry("key", &self.key)?;
        entry.serialize_entry("value", &self.value)?;
        entry.end()
    }
}

fn wide((upper, lower): (u64, u64)) -> u128 {
    u128::from(upper) << 64 | u128::from(lower)
}

/// The rows of its child vector a list or map entry holds, or `None` when it
/// names rows the child does not have.
fn entry_rows(entry: ffi::duckdb_list_entry, child_rows: u64) -> Option<Range<u64>> {
    let end = entry.offset.checked_add(entry.length)?;
    (end <= child_rows).then_some(entry.offset..end)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A vector is read at the rows its entries name, so an entry that names
    /// rows past its child is refused, not read. No query produces one; a
    /// damaged file might.
    #[test]
    fn data_result_a_list_entry_past_its_child_vector_is_refused() {
        let rows = |offset, length, child_rows| {
            entry_rows(ffi::duckdb_list_entry { offset, length }, child_rows)
        };
        assert_eq!(rows(0, 0, 0), Some(0..0));
        assert_eq!(rows(2, 3, 5), Some(2..5));
        assert_eq!(rows(5, 0, 5), Some(5..5));
        assert_eq!(rows(0, 5, 2), None);
        assert_eq!(rows(2, 4, 5), None);
        assert_eq!(rows(6, 0, 5), None);
        assert_eq!(rows(u64::MAX, 2, u64::MAX), None);
    }
}
