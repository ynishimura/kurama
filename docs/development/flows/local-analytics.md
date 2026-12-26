# Data analysis flow

How `kurama data` plans, enumerates and runs a query over local or S3 files and
local SQLite files.

Data analysis: `dispatch.rs` -> `commands/data.rs`, with typed plans and
output in `data_plan.rs` / `data_render.rs`, bounded local/S3 enumeration
in `adapters/data_inputs.rs` / `adapters/aws/s3_data.rs`, and ephemeral
execution in `adapters/duckdb/`. SQL validation preserves CTE scope and
declaration order, and a statement it refuses becomes a `SqlFault`
(`duckdb/refusal.rs`, `domain/types/sql_fault.rs`): the message, its place and
the next action, which the command line, the explorer and MCP only show; results
are read from the engine's vectors through reviewed entry points and a small
exception-catching bridge. A SQLite file is no file of DuckDB's: the tables the
statement names are read with the SQLite of `kurama db`
(`adapters/database/sqlite_snapshot.rs`) and copied into the session
(`duckdb/sqlite_tables.rs`). Each bucket is read where it lives: a
region the request names (`--region`, the workspace, `[s3.*]`, a regional
S3 URL host) is used as it is, and otherwise the AWS profile's region only
signs the first request, which S3 corrects once through
`x-amz-bucket-region`; the later HEAD/LIST calls and that bucket's httpfs
secret follow it, while AssumeRole stays in the profile's region.
`max_source_bytes` bounds only what an operation reads end to end, so a
metadata read and a Parquet scan are not refused for size; `--describe` on
Parquet adds the footer facts (`duckdb/parquet_summary.rs`), an S3 run
reports the requests and bytes it moved (SDK counters plus the engine's own
HTTP log, `duckdb/transfer.rs`), what DuckDB leaves out of
a CSV is asked before its view is made (`duckdb/unread_text.rs`), a terminal gets the elapsed seconds, and a
cancelled wait names the columns the statement referenced.

The explorer (`kurama data <WORKSPACE>`, or `--explore`) is
`src/shell/tui/data.rs`: it implements the `Tables` trait of the database
explorer (`src/shell/tui/database/`), which draws, moves, searches and asks at
most one request at a time. Each request is one `kurama data` request, run by
`src/shell/data_analysis.rs` as the command line runs it, so the limits, the
read-only check and the check for changed inputs are the same code. The inputs
are resolved before the screen opens, one role serves the whole screen, and
`Esc` interrupts the engine. A `SqlFault` of the statement on the SQL tab is
drawn under it with the cursor at its place (`tui/database/statement.rs`); every
other failure is the error box.

Files: `cargo xtask map local-analytics`.
