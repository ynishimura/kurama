//! Catch all C++ exceptions around the calls that allocate outside DuckDB's own try blocks.
#include "duckdb.h"

extern "C" duckdb_logical_type kurama_column_type(duckdb_result *result, idx_t index) noexcept {
    try { return duckdb_column_logical_type(result, index); }
    catch (...) { return nullptr; }
}

extern "C" duckdb_logical_type kurama_child_type(duckdb_logical_type type, idx_t index) noexcept {
    try {
        switch (duckdb_get_type_id(type)) {
        case DUCKDB_TYPE_LIST: return duckdb_list_type_child_type(type);
        case DUCKDB_TYPE_ARRAY: return duckdb_array_type_child_type(type);
        case DUCKDB_TYPE_STRUCT: return duckdb_struct_type_child_type(type, index);
        case DUCKDB_TYPE_MAP: return index == 0 ? duckdb_map_type_key_type(type) : duckdb_map_type_value_type(type);
        case DUCKDB_TYPE_UNION: return duckdb_union_type_member_type(type, index);
        default: return nullptr;
        }
    } catch (...) { return nullptr; }
}

// The name of a struct field, a union member or an enum value; freed with duckdb_free.
extern "C" char *kurama_child_name(duckdb_logical_type type, idx_t index) noexcept {
    try {
        switch (duckdb_get_type_id(type)) {
        case DUCKDB_TYPE_STRUCT: return duckdb_struct_type_child_name(type, index);
        case DUCKDB_TYPE_UNION: return duckdb_union_type_member_name(type, index);
        case DUCKDB_TYPE_ENUM: return duckdb_enum_dictionary_value(type, index);
        default: return nullptr;
        }
    } catch (...) { return nullptr; }
}

extern "C" duckdb_state kurama_append_blob(duckdb_appender appender, const void *data, idx_t length) noexcept {
    try { return duckdb_append_blob(appender, data, length); }
    catch (...) { return DuckDBError; }
}
