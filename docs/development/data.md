# Embedded file analysis

`kurama data` reads local and S3 CSV, JSONL/NDJSON (including gzip) and
Parquet, and local SQLite files, through DuckDB 2.0.1, without importing them into a
persistent database or requiring the DuckDB CLI. From `[s3.<name>]` it takes only the credential
reference and bounded S3 input enumeration; browsing a bucket is `kurama s3`.
On a terminal, `--explore` or a workspace without an operation opens the data
explorer (`src/shell/tui/data.rs`), the database explorer's screen over the same
plan and engine.

```sh
kurama data ./events.jsonl
kurama data 'https://my-bucket.s3.amazonaws.com/orders.parquet' --aws-profile dev
kurama data ./events.jsonl --query 'SELECT count(*) FROM data' --jq '.rows'
kurama data events.csv shop.db --query 'SELECT c.name, count(*) FROM events e JOIN shop.customers c ON c.id = e.customer_id GROUP BY c.name' --json
kurama data --from ./orders.csv --type 'amount=DECIMAL(18,2)' --describe data --json
kurama data --from ./events.jsonl --query 'SELECT event.name, count(*) FROM data GROUP BY event.name' --json
kurama data --from './orders/*.parquet' --preview data --columns amount --max-rows 20 --json
kurama data --from 's3://my-bucket/month/*.parquet' --aws-profile dev --region ap-northeast-1 --query 'SELECT sum(amount) FROM data' --json
kurama data lake --file ./monthly.sql --export ./monthly.parquet --json
kurama agent data --json
kurama status --kind data --json
```

Named workspaces can join multiple sources. Relative workspace paths require
an absolute `root_dir`; ad-hoc, SQL and export paths are relative to the caller.

A positional argument containing `/` or ending in a supported file extension is
shorthand for `--from`, and several of them are several inputs; another name selects a
workspace, and stands alone. Put the inputs or the workspace
before an option whose TABLE is omitted. Ad-hoc input without an operation
previews at most 100 rows. A workspace without one opens the explorer on a
terminal and is `DATA_INVALID` elsewhere.
`--describe`, `--preview` and `--summary` may omit TABLE when there is exactly
one table, including in a JSON request. Several tables require a name.
`--dry-run` without an operation remains a static input plan.

Ad-hoc S3 HTTPS object URLs (standard virtual-hosted or path-style, global or
regional endpoints) are converted to `s3://bucket/key`. Query and fragment are
discarded, and percent-encoded keys are decoded once without changing `+`,
repeated slashes or dot segments. URL credentials are never used for requests
or included in result metadata. `versionId`, `partNumber` and URL keys containing
glob characters are refused. Use `s3://` for explicit input globs; other HTTPS
services, website endpoints and custom domains are unsupported.

S3 still requires `--aws-profile` or `--s3-source`; bucket names never choose
credentials. A region named by `--region`, the workspace, `[s3.*]` or a regional
HTTPS input host is used as it is. Without one, the AWS profile's region is only
where the first request is signed: S3 answers a request routed to the wrong
region with the bucket's own in `x-amz-bucket-region`, and kurama retries that
request there once. The remaining HEAD/LIST calls and the httpfs secret of that
bucket then use the region S3 named, so a bucket outside the profile's region is
read where it lives instead of failing with `PermanentRedirect` or crossing
regions. A named region is never corrected: the 301 becomes `DATA_REJECTED`
naming both regions, with a hint to use the bucket's. A 301 without
`x-amz-bucket-region` cannot be followed and becomes `DATA_REJECTED` naming the
region the request was signed for, with a hint to set the bucket's region; no
301 is reported as a permission. AssumeRole keeps the AWS profile's
region: where STS is called is not where a bucket lives. `meta.region` reports
where the buckets were read, comma-separated when they live in several regions,
and `meta.region_source` whether that region was `named`, is the `profile`'s
(where the first request is signed, not yet confirmed: what `--dry-run` shows)
or what S3 answered for each `bucket`. Pasting a signed URL into a command can put it
in shell history and argv before kurama runs. Prefer `--request -` with `args.from`
passed through stdin; do not save signed URLs in config, request files or logs.

`--jq FILTER` implies JSON mode and applies to the result envelope (including a
dry-run plan). It prints a line for each result, a string raw, as in every command
with `--json`. For example, `--jq '.rows'`
returns the rows alone. A filter that does not fit the envelope is `JQ_ERROR`, which
names kinds of values and no value, with no stdout. Incomplete queries and byte-limited results still exit 1 even if the projection
omits truncation metadata; a row-limited preview is a successful window (exit 0). Query result limits still apply
before projection, and failed projection does not publish an export file.

JSONL inputs contain one JSON object per line. Extensions `.jsonl`, `.ndjson`,
`.jsonl.gz` and `.ndjson.gz` select the JSONL reader; named sources can set
`format = "jsonl"` for other filenames. DuckDB infers columns and nested
structures; missing fields become NULL. Use field access such as `event.name`
and SQL casts for conversions. CSV reader options (`types`, `header`,
`delimiter`, `comment`, `date_format`, `timestamp_format`) apply only to CSV. A CSV
that DuckDB reads and does not open with those it was given is `DATA_INVALID`, and
the message names each of them with what it takes: a wrong value and content that
does not fit are the same kind of error there (`DataError::Refused`), and the SQL is
kurama's own (`name_csv_options`). A file that cannot be read and a memory limit
stay `DATA_FAILED`. Malformed
JSONL rows fail the query. Export formats remain CSV and Parquet.

A malformed CSV row fails the query too, but DuckDB leaves out the leading lines
that do not fit the columns it settles on, and tells only `sniff_csv`
(`SkipRows`). `adapters/duckdb/unread_text.rs` asks it once for each CSV source
that the request reads rows or columns of, with the options of the read
(`csv_options` in `duckdb/sql.rs`), about its first file.
`meta.sources[].skipped_lines` is the answer, absent when it is 0, and the text
output and the explorer say the same. No answer holds a skipped line. With `header`
or `delimiter` set, a line that would be counted fails the request instead.
Only the `types` are left out of the question, which it would refuse where the
first file lacks the column; they do not change which lines are read.

The same answer names the character that begins a comment (`Comment`), which is
`meta.sources[].guessed_comment` and a note of its own. DuckDB settles on `#` where
a line that begins with it fits badly, in the middle of a file too. Such lines are
gone then, unquoted values end at their first `#`, and a row whose last value would
be empty before the `#` is gone whole. `comment` of the source (`--comment`)
decides it instead: `#` keeps the comments without a note, and an empty one has
none, so each line is a row or fails the request. Without a `delimiter`, DuckDB may
then settle on one that fits such lines too, and read a single column.

The same answer has the format of the dates (`DateFormat`, `TimestampFormat`) and the
columns that have them. Where the format can be read in another order (day and month,
or a year of two digits in front and the day) and is not given, kurama asks a second
time with the two exchanged. When all of these columns are dates then too, the order was
a guess: `meta.sources[].guessed_date_format` or `guessed_timestamp_format`, and a note.
DuckDB answers from the beginning of the file, about 20,000 rows, so a day after the
12th that comes later settles nothing.

A path that names a file that is there is that file, and any other a pattern
(`data_inputs.rs`). DuckDB reads every path as a pattern, so it gets each `*`, `?` and
`[` of a file as a class of one character (`path_sql`). In a path with a class it takes
`\` for a `/`, so a file with both in its path is refused (`local_file`). In S3 it would
list the bucket for a class, so a key that has one is refused.

The number is about the first file alone, and a note about several files says that
the others may lose lines too. kurama does not change how DuckDB reads a glob, and
that depends on the files:

- After a title in the first file, a file without one loses its header, and its
  first row is taken for the header.
- A file whose header is not where the first one has it, or whose delimiter or line
  ends differ, is read in its own way, and with `union_by_name = true` every file is.
- Where the first file loses none, nothing is said, whatever the others lose.

The question reads a sample at the head of the file, which the query then finds in
the cache: a few hundredths of a second for a local file of any size (600 MB
measured), and one more HEAD for a source on S3, whatever the number of its objects.

```toml
[s3.assets]
aws_profile = "dev"
region = "ap-northeast-1"

[data.lake]
root_dir = "/absolute/path/datasets"
s3_source = "assets"

[[data.lake.sources]]
name = "orders"
path = "s3://my-bucket/month/*.parquet"

[[data.lake.sources]]
name = "customers"
path = "customers.csv"
types = { customer_id = "VARCHAR" }
```

```sh
kurama data lake --query 'SELECT c.region, sum(o.amount) AS sales FROM orders o JOIN customers c USING (customer_id) GROUP BY c.region' --json
```

Operations are `--tables`, `--describe TABLE`, `--preview TABLE`,
`--summary TABLE`, or `--query SQL` / `--file SQL_FILE`. Only queries accept
`--explain` or `--export`. Summary is DuckDB's whole-input `SUMMARIZE` operation
(count, min/max, null percentage and its other statistics); it is never automatic.
Preview defaults to 100 rows. `--request FILE` and `--request -` accept the same
typed operations; only `-` reads stdin. They cannot be mixed with operation
arguments. The capability document separates `request_operations` from `result_operations`;
explain and export are modifiers of a query request. Request and result schemas
are generated from the same Rust types used at execution. Resource defaults
use the request field names, including `query_timeout_secs`.

```json
{"operation":"query","args":{"sql":"SELECT count(*) AS count FROM orders","max_rows":100}}
```

SQL uses registered source views, the tables of SQLite files and CTEs. One file given
by its path is the view `data` and has a second name, its own without the extension (`own_table_name`): a
view of that name is made only for a statement that reads it, as a view opens the
file. `--describe`, `--preview` and `--summary` settle either name on `data`. A
glob has no second name, and neither has a file called `data`. Of several files each has
its own name only. Single read-only SELECT statements,
aggregates, JOINs, windows, and pure `range` / `generate_series` / `unnest`
table functions are supported. DuckDB parses the statement and its table
references with CTE scopes and declaration order preserved; catalog inspection
(`SHOW`, `DESCRIBE` inside user SQL) and unknown table reference classes are
refused by an allowlist. Arbitrary table functions (including secret introspection and
dynamic SQL), DDL, DML, COPY, INSTALL, LOAD and ATTACH are rejected. Internal
export and view creation use separate paths. Only the resolved exact input
files and an export's temporary file are allowed external paths. This is not
an OS sandbox for hostile SQL or hostile file formats.

A statement refused before a row is read says why: an unknown column or table, a
column that cannot be used where it stands, a syntax error, or a statement that is
not one SELECT, each with its line and column (in characters, over the statement
as it was typed) when DuckDB knows the place. `adapters/duckdb/refusal.rs` rebuilds
the reason from the type, subtype, position, name and candidates of DuckDB's
structured error (`errors_as_json`) and from the parsed tree; its text is never
passed on, as it can quote a cell, a path or a literal. A name is repeated only when
it is letters, digits, `_`, `-`, `.` and spaces (`PlainName`): any other one can be a
signed URL. The names are the ones `--describe` lists, so for a CSV without a header
they are the values of its first row. The tables there are, or the columns of the
tables the statement reads, are listed after the place, at most ten (`NameList`);
the columns come from the catalog, so no file is opened again. A reason kurama does not read keeps the
general message, and S3 refusing the reads of the check stays an S3 error.

Result columns remain ordered, including duplicate names. A number is a JSON
number with the digits the engine gives, of any length: `CellValue`
(`src/domain/types/cell_value.rs`) holds the literal and writes it as it is, so no
digit passes through a float. `NaN`, `inf` and `-inf` are strings, as JSON has no
number for them. Null is JSON null, booleans are booleans, binary is base64, and a
nested value is its JSON in a string: the text output prints that same string. Dates and times are ISO 8601 text
(`2024-02-29`, `12:34:56.500`, `2024-02-29T12:34:56.123456`): a year outside
0000-9999 carries a sign, a TIMESTAMP WITH TIME ZONE is the instant in UTC
with `Z`, a TIME WITH TIME ZONE keeps its offset (`12:34:56+09:00`), and the
engine's `infinity` and `-infinity` are spelled that way. Column `data_type`
uses Arrow's type spelling, except that an unsigned 128-bit integer keeps the
DuckDB name `UHUGEINT`, at the top level and inside a nested type.
Results were once read through Arrow; they are now read from DuckDB's own
vectors, and `src/adapters/duckdb/engine_type.rs` writes the same names, with
one exception: a GEOMETRY with a CRS, where it is nested in another type, is
named with the metadata of a GEOMETRY without one (Arrow's name carried the
CRS in the form the engine converts it to, PROJJSON where it knows one, and
the C API gives the definition only).
`tests/fixtures/data/engine_types.json` pins 106 queries: the name and the
values of every column of `test_all_types()`, and of the types and shapes
that function does not reach. It holds what the Arrow reader answered, but
for what that reader could not print and this one does: a zoned timestamp, a
zoned time's offset, `infinity`, a year before -262143 or after 262142, the
time `24:00:00`, and `UHUGEINT` inside a nested type. A VARIANT column has no
name: it fails the query, as it did.
Non-JSON output escapes terminal control characters.

`--describe` on a Parquet source adds a `parquet` block to the result: the
number of objects whose footer was read (and how many were left out), the row
groups in total and the largest count in one object, the rows, and one entry
per column with its Parquet physical type, compressed and uncompressed bytes
and whether any row group carries min/max statistics. Footers are read for at
most 100 objects, the same bound the `meta.inputs` list uses. The logical type
stays in the describe rows. Text mode adds one line under the column table;
the per-column detail is JSON only. Other formats have no `parquet` block.
`meta.next_actions` names the column that dominates the read and the columns a
filter cannot skip row groups on. The Parquet metadata table functions are
reachable only from this path: the SQL validator's allowlist is unchanged, so
`--query 'DESCRIBE data'` and `parquet_metadata(...)` in user SQL are still
refused.

## SQLite files

A table of a SQLite file is `FILE.TABLE` (`TableName`, `src/domain/types/table_name.rs`),
as `kurama db FILE --tables` lists it: a schema of the session has the name of the
file. DuckDB never opens the file. Its `sqlite` extension is not in the binary, and
would need the file as an allowed path; the file is not one here, so SQL cannot reach
it in another way either. kurama reads it with the SQLite of `kurama db`
(`adapters/database/sqlite_snapshot.rs`) and appends the rows to tables of the session
(`adapters/duckdb/sqlite_tables.rs`).

- **What is read.** The names of the tables and views, for `--tables` and the errors.
  Then, of the tables that the parsed statement names, the types of the values and the
  rows. `--describe` reads the types alone. `--preview` reads as many rows as it shows and
  one more, and the types of these: a later row can have another. `--explain` copies the
  rows as the query does, because the plan over an empty table is another plan.
- **One state.** A file is open read-only in one transaction from the first name to the
  last row, so a table and another one of the same file fit each other. In WAL mode a
  writer goes on meanwhile. With a rollback journal, the default of SQLite, its commit
  waits until the copy ends, or fails when the writer's own busy timeout is shorter.
- **Locks.** A file that a writer holds is tried again for 1 second, or half of a
  shorter timeout, and then it is `DATA_FAILED` with the reason. kurama waits
  itself: SQLite's own wait does not end on Ctrl-C.
- **What stays beside the file.** Nothing, of a file that nobody has open and no crash
  left a journal of. A database in WAL mode is opened as `immutable` then, as SQLite
  would else make a `-wal` and a `-shm`. No lock keeps a writer away, and the check for
  changed inputs that CSV has follows. With a `-wal` that has changes SQLite needs a `-shm`:
  it makes one after a writer that crashed, and it stays. A writer that closes the
  file while kurama reads leaves its `-wal` and `-shm` to kurama, which may not take them
  away. The next program that writes to the file does. A rollback journal of a crashed
  writer has to be undone in the file: `DbFailure::UnfinishedChange` says so.
- **Types.** SQLite types values and not columns, so one scan asks for the types that
  the values of each column have (`ColumnKind`): integers are BIGINT, integers and reals DOUBLE,
  texts VARCHAR, blobs BLOB, without a value the declared type decides. Anything else is
  text as SQLite writes it, and so are reals beside an integer beyond 2^53, which a
  DOUBLE would round. `meta.sources[].mixed_columns` has the names, and the text output a
  note. A statement that fails over a type or a value names them too
  (`SqlFaultKind::MixedTypes`). `TRY_CAST` is what they need: `CAST` fails at the first
  value that does not fit. No value is changed to NULL, and one column is refused: a TEXT
  that is not UTF-8, also where the statement does not name it. The hint has the
  `kurama db` that reads the table without it. A column without a name is `column0`, after
  its place, as DuckDB calls that of a CSV.
- **Size.** The whole file with its `-wal` counts for `max_source_bytes`, as nothing tells
  how much of it a table is. The scan for the types of `--describe` is not counted, as
  nothing of it reaches the session; the timeout ends it.
- **Memory.** The copied values are written into the table after each 4 MiB, and its
  blocks spill under `memory_limit` as those of any table do. Beside that limit are the
  4 MiB and the rows that SQLite reads ahead, four: 60 rows of 20 MB took 306 MB with
  a limit of 100 MB. A statement that reads the large values needs more: DuckDB reads up
  to 2,048 rows of a column at once, and has them in memory together.

A name that would hide a schema of the engine (`main`, `temp`, `information_schema`) is
`data` instead: `data.orders` of `main.db`. Two inputs of one name are refused. A file on S3 and a
glob are refused, as SQLite reads one local file.

## Limits and completion

Defaults: 1 GB DuckDB memory, two threads, 60 seconds, 1,000 result rows,
8 MiB serialized result rows (minimum 2 bytes for the JSON array), 1,000 examined input candidates and 10 GiB of
selected input sizes. Spill is enabled with a 10 GB limit. All are configurable
under `[data.*]` or with the corresponding CLI options shown by `data --help`.
The integer component of `memory_limit` and `max_temp_directory_size` must be
in `1..=18446744073709551615` (u64), followed by a supported size unit.
The published schema checks the syntax with a pattern and documents this numeric
bound in each field's description; runtime validation rejects larger integers.
`max_rows` and `max_result_bytes` bound returned rows, not scan volume; provenance
and column metadata are additional. No result limit is inserted into the user's SQL.

`max_source_objects` bounds enumeration for every operation: a glob wider than
it stops while the candidates are being listed, whatever is asked of them.
`max_source_bytes` is different. Object size is not transfer and not cost, so
it bounds only the objects an operation reads end to end:

<!-- checked against `DataRequest::spends_byte_budget` by tests/architecture/ -->

| Operation | CSV / JSONL | SQLite | Parquet |
| --- | --- | --- | --- |
| `--tables`, `--describe` | no | no | no |
| `--explain` | no | yes | no |
| `--preview TABLE --columns NAME`, `--query`, `--export` | yes | yes | no |
| `--preview TABLE` without `--columns`, `--summary` | yes | yes | yes |

A row format is read from the first byte to the last, so its object size is its
transfer whatever is asked of it. A columnar one is refused for its size only
when the request is known to read every column: `SUMMARIZE` computes statistics
for all of them, and a preview without `--columns` selects all of them.
Arbitrary SQL is not assumed to read every column -- refusing it for size would
refuse `count(*)`, which reads statistics only -- so `--query` and `--export`
on Parquet are bounded by the query timeout, the memory limit and the result
limits instead. `--dry-run` never reaches the check: it reads no inputs at all.

So `--describe` and `count(*)` work on a Parquet object larger than the budget,
while the same budget still refuses a full CSV scan and a `--summary` of the
same Parquet.

The projection saving is real over S3, not only for a local file: reading one
column of a 1,031,140-byte object measures 97,577 bytes transferred across 15
requests (`data_s3_requests_and_transferred_bytes_are_measured`). What the
exemption does not cover is a request that reads every column anyway, which is
why `--summary` is in the row above. `meta.bytes_transferred` is what says
which of the two happened on a given run.

Result limits produce `truncated: true` and a stop reason. A preview stopped
by `max_rows` succeeds with exit 0; byte limits and incomplete non-preview
results exit 1. Arbitrary SQL
has no continuation cursor. Export writes the complete query result without the
display limit, refuses existing destinations, and publishes with no overwrite
only after execution and input checks succeed. Errors leave no completed export.

The input/query deadline starts after MFA and AssumeRole complete, so
authentication keeps its own timeout and error category, and Ctrl-C there ends
the process. Afterwards Ctrl-C and timeout interrupt the engine, and the worker
is joined before exit.
No query is automatically retried. A late fetch error is checked separately from
end-of-results. Driver error strings are not exposed because they can contain
SQL, cells or credentials; what a refused statement says instead is above.

JSON mode emits at most one stdout result and one stderr error document, with
no progress/log lines. Existing commands retain their text error format. Data
errors use `DATA_INVALID` (2), `DATA_FAILED` (1), `DATA_REJECTED` (4); existing
profile, configuration, authentication and AWS errors retain their existing
codes and exit categories. JSON errors include the cause chain, actionable
hint where available and a matching next action; no retry is automatic. `status --kind data` reads
configuration only and reports `connection_status: not_checked` / unknown auth.
While the engine runs, a person watching gets one line on stderr that is
rewritten once a second: `# scanning 12s`, ended before the result or the
error. Only the elapsed seconds; how far along a scan is cannot be observed,
so no percentage, estimate or byte count is invented. It appears only when
stderr is a terminal and the mode is not `--json` or `--jq`; a pipe, CI and
JSON mode get nothing, not even a carriage return. Credential acquisition has
its own output and is not counted here.

`meta.request_count` and `meta.bytes_transferred` are filled only for a run
that read S3, and only when both halves could be counted: the SDK's HEAD and
LIST calls (redirect retries and the final change check included) and the
engine's own reads, which are counted from the HTTP log it keeps in memory for
the session. A local run transfers nothing and leaves both `null` rather than
reporting zero. `bytes_transferred` is the object bytes the engine asked for --
a range `GET` by the range, a whole-object `GET` by its `Content-Length`; a
HEAD carries no body and counts only as a request, and the bodies of HEAD and
LIST responses are not measured. `input_bytes` is never copied into it: one is
the size of the objects selected, the other is what moved, and comparing them
is the point. If the engine's log cannot be read both stay `null`.

Accounting is not free: DuckDB keeps the HTTP log in an in-memory store that
`memory_limit` does not count and `allow_spill` cannot relieve, one row per
request holding the URL and every header. A scan issuing tens of thousands of
range reads therefore adds memory the configured limits do not see. It is only
enabled for an S3 run, and the session is dropped as soon as the numbers are
read.

A wait that ends early says what it was doing. The JSON error of a timeout or
an interrupt carries `elapsed_ms` and `columns`: the column names the statement
references, taken from the parsed statement, with qualifiers dropped. A query
that names none of them -- `SELECT *`, a full preview, a summary -- reports an
empty list, and so does a query that never reached validation. Column names are
schema, not content: no SQL text, literal or cell value is echoed.

`--dry-run` reads configuration and, for S3 region fallback, the AWS profile;
it does not enumerate/read input files, start DuckDB or acquire credentials.

Spill and the extracted extension live in a private `kurama-data-*` directory
under the process temporary directory (`TMPDIR` on macOS). Normal completion
and handled interruption remove it. After a crash, remove the particular
abandoned directory when no matching operation is running. The engine memory
limit is not a strict process RSS limit. Input size is not a transfer/cost
limit, and bounds only the operations and formats named under "Limits and
completion".

S3 reads use one explicit role credential set from the existing MFA/AssumeRole
path. There is no inherited AWS credential fallback, `aws` extension, persistent
secret, or automatic credential refresh/retry. Each bucket gets an in-memory
CONFIG secret; credentials never enter argv, result output or files. Temporary
secret SQL buffers on the Rust side are zeroized on drop; DuckDB may keep its
own in-memory copies. Temporary secret scope selects credentials; IAM remains the permission boundary.

Known keys use HEAD without LIST. In local and S3 globs, `*` stays within one
path component; use `**` to span directories. Resolved filenames containing
`*`, `?` or `[` are refused because DuckDB would expand them again.
Globs list the fixed prefix with a bound on
all candidates, even those that do not match. Exceeding a bound aborts before
any analysis. Input size/ETag/version (where observed) and timestamps are
reported; at most 100 input records are returned with an omitted count. A final
HEAD detects changes before output/export publication. This is `best_effort`,
not a transaction across objects or version-pinned reads. Transfer/request
measurements are null because they are not measured by the production adapter.

## Building and updating DuckDB/httpfs

`libduckdb-sys = 1.20001.0` bundles DuckDB 2.0.1 with CSV, Parquet and JSON.
`build.rs` fetches the official signed httpfs archive for that exact engine ABI
and target, verifies the pinned SHA-256, and embeds the archive in the binary.
Supported build targets are macOS arm64/x86_64 and Linux arm64/x86_64 GNU. Building
requires the normal C++ toolchain and curl. No extension download or lookup of
the user's extension directory happens at query time. DuckDB also verifies the
extension signature/version on loading; unsigned extensions remain disabled.

Downloads use HTTPS-only redirects and a staging file; only a verified archive
is renamed into the versioned cache. A bad cached hash triggers a fresh download.
The embedded extension version is tested against the linked engine.

For an offline build, supply the matching archive via `KURAMA_HTTPFS_ARCHIVE`.
The same hash verification applies. To update: use `cargo add` for the engine,
update the version URL and per-target hashes from official HTTPS artifacts,
and rerun the native and signed S3 tests from an empty extension environment
on every supported platform. Do not update the library without its extension.

httpfs reads a CA bundle from the file system to verify S3's certificate, and
external access is off, so when an input is on S3 kurama adds the first of the
bundles httpfs looks for that exists (`CA_BUNDLES` in
`src/adapters/duckdb/mod.rs`) to `allowed_paths`. The S3 fakes speak plain
HTTP: only a read of real S3 shows a bundle httpfs cannot open.

The code uses DuckDB's C statement/chunk API through `libduckdb-sys`, with
owned handles, because the higher-level API can execute preceding statements
when preparing a multi-statement string and does not expose late fetch errors
in the required way. Each fetched chunk is read in place: `cell.rs` reads a
value from the vector layout the column's type declares (a chunk is flat when
it is fetched), and a list entry that names rows its child vector does not
have fails the query instead of being read. The type calls that allocate have
a small C++ `noexcept` bridge (`type_bridge.cpp`), and so has the append of a blob,
because the bundled C API has allocations outside its catch blocks. Reviewed entry points are enforced
by an architecture test; owned handles release results, chunks and logical
types. Tests cover late errors, cancellation, scoped SQL, result precision and
bounded row conversion. The result byte limit bounds serialized row conversion
before values are materialized in Rust; it does not cap chunks already owned
by DuckDB.

Validation here uses the native engine on macOS arm64 and signed S3/STS fakes,
and the two `data_throwaway_s3_*` cases read buckets in real S3, in the
profile's region and in another one (`cargo xtask verify --layer throwaway
local-analytics`). It does not establish SSE-KMS behavior, release
compatibility on the other targets, a 10-million-row performance budget, or
real spill performance.
Those remain follow-up acceptance items for the complete issue.

Primary references: [DuckDB Rust client](https://duckdb.org/docs/current/clients/rust/overview),
[JSON loading](https://duckdb.org/docs/current/data/json/loading_json),
[S3 support](https://duckdb.org/docs/current/core_extensions/httpfs/s3api),
[S3 URL forms](https://docs.aws.amazon.com/AmazonS3/latest/userguide/VirtualHosting.html),
[external access and secrets](https://duckdb.org/docs/current/operations_manual/securing_duckdb/overview).
