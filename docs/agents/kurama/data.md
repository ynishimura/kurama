## `kurama data`

Start with `kurama agent data --json` for the versioned capability
document and request schema. `kurama status --kind data --json` lists configured
workspaces with `connection_status: "not_checked"`; it never reads data or
acquires credentials. A workspace's `sources` register named SQL views.

```bash
kurama data ./events.jsonl --jq '.rows'
kurama data --from ./orders.csv --describe data --json
kurama data events.csv shop.db --query 'SELECT c.name, count(*) AS n FROM events e JOIN shop.customers c ON c.id = e.customer_id WHERE e.kind = $$error$$ GROUP BY c.name ORDER BY n DESC LIMIT 3' --json
kurama data ./events.jsonl --query 'SELECT count(*) FROM events' --json
kurama data --from ./orders.csv --type 'customer_id=VARCHAR' --preview data --json
kurama data --from 's3://bucket/orders.parquet' --aws-profile ops --region ap-northeast-1 --query 'SELECT sum(amount) FROM data' --json
kurama data lake --request ./query.json --json
kurama data lake --file ./monthly.sql --export ./monthly.parquet --json
```

Choose a configured `[data.<name>]`, or input files: positional, or each with
`--from PATH_OR_S3_URI` (`args.from` of a request, always a list). One file is the
table `data`, and the same table under its own name: `FROM orders` for
`orders.csv`, and `FROM "order.2026-08"`, in quotes, for a name that SQL does not
take as it is. Several files (a glob), and one
with `*`, `?` or `[` in its path, are the table `data` only. With several inputs each has
its own name only, and two of one name are refused: name them in a `[data.*]` workspace.

The tables and views of a SQLite file (`.db`, `.sqlite`, `.sqlite3`; local, one
file) are `FILE.TABLE`, also when it is the only input: `shop.customers` of `shop.db`,
in `--query`, `--describe`, `--preview` and `--summary`. An error has a name in quotes,
`"shop"."customers"`, and these three take that too: a file `shop.customers.csv`
beside it is `"shop.customers"`. The rows of the tables that the
request names are copied into the session, in one read transaction. Nothing else of the
file is read, but its whole size counts for `--max-source-bytes`, also with `--explain`.
It is not changed. A writer can go on while a file in WAL mode is read. With
a rollback journal, the default of SQLite, it waits until the copy ends, or fails with
`database is locked` when its own timeout is shorter. A locked file is
`DATA_FAILED` after a second: try again. SQLite types values and not columns, so the
values of the table decide, for `--preview` those of the rows that it shows: whole numbers
are a BIGINT, numbers a DOUBLE, texts a VARCHAR and bytes a BLOB. A column that holds
several of them, or fractions beside whole numbers beyond 2^53, is read as text, and
`meta.sources[].mixed_columns` names it as `TABLE.COLUMN`: use `TRY_CAST(amount AS DOUBLE)`,
which makes NULL of what is no number, where `CAST` fails. A TEXT that is not UTF-8
is `DATA_FAILED`, also in a column that the query does not name: the hint is the `kurama db`
that reads the table without it. A date is the text or the number that the file has:
`CAST(day AS DATE)`. A PostgreSQL or MySQL database is no input.

Operations: `--tables`, `--describe TABLE`, `--preview TABLE`,
`--summary TABLE`, `--query SQL` or `--file FILE`. Query may add `--explain`
or `--export LOCAL.csv|LOCAL.parquet`. `--request FILE` accepts a strict JSON
request such as `{"operation":"query","args":{"sql":"SELECT count(*) FROM orders"}}`;
only `--request -` reads stdin. `--dry-run` resolves configuration but does
not enumerate or read inputs, acquire credentials, or start DuckDB.

Paths/globs and S3 URIs/HTTPS object URLs also work as the positional input, so
a `[data.*]` that is called like one, with a `/` or the extension of a data
file, is `CONFIG_INVALID`.
Ad-hoc input without an operation defaults to preview (at most 100 rows).
A workspace without an operation, and `--explore` after any input, open an
explorer for a person, only on a terminal: elsewhere it is `DATA_INVALID` and
exit 2. An agent names an operation. `--describe`, `--preview` and
`--summary` may omit TABLE when exactly one table exists. `--jq FILTER`
implies JSON mode and prints a line for each result: `.rows[] | @tsv` for the
rows as tab-separated text (`@csv` too), `.rows` for all of them as one array.
Always check the exit code because truncation still fails.

S3 HTTPS inputs are normalized to `s3://`; URL query credentials are discarded.
Use an explicit AWS profile/S3 source. Bucket names and URL credentials never
select authentication. `--region` is optional: without it each bucket is read in
the region S3 reports for it, and `meta.region` says where that was; with it the
named region is used as it is, and a bucket elsewhere is `DATA_REJECTED` naming its region. `meta.region_source` says which: `named`, `profile` (only where the first request is signed, as a dry run reports it) or `bucket`. An S3 301 is a region mismatch, never a permission: the error names the region the request was signed for and the hint the fix. AssumeRole keeps the AWS profile's region. Versioned/partial object URLs and URL keys containing
glob characters are unsupported. Pass a signed URL as `args.from` via
`--request -` to keep it out of argv and shell history; do not persist it.

Inputs support CSV, JSONL/NDJSON (also gzip), Parquet and SQLite. JSONL schema is
inferred, nested fields are accessible in SQL, and missing fields become NULL.
Malformed rows fail the query; CSV reader options apply only to CSV, and to one: with two
CSV files give each its own in a `[data.*]` workspace. A CSV that
does not open with the options it was given is `DATA_INVALID`, and the message names
each option with what it takes; where each is right, the content of the file is at
fault. A file that cannot be read is `DATA_FAILED`.
Leading lines of a CSV that do not fit its columns (a title, a short row) are not
read, and `meta.sources[].skipped_lines` says how many; it is absent when none
were. A count or a sum is without them: check it, and pass `--header` or
`--delimiter` (in a workspace, set `header` or `delimiter` of the source) to have
such a line fail the query. For a glob the number is about the first file
only, and the others may lose lines too, also when it is absent: query a file on its
own to know its number.
`meta.sources[].guessed_comment` is the character DuckDB took for the start of a
comment: rows can be missing and values cut (`a # b` is read as `a `). Look at the
file and decide: `args.comment` or `--comment` (in a workspace, `comment` of the
source) is `"#"` for a file with comments and `""` for one without, where a line
that is no row fails the query. For a glob the guess is about the first file only,
and the others may have comments too, also when it is absent.
`meta.sources[].guessed_date_format` (`guessed_timestamp_format` where they have a
time) says how the dates of a CSV are read when they are dates in another order too:
`01/02/2024` is February 1st with `%d/%m/%Y`. Find out which one the file means, and
pass it: `--date-format '%m/%d/%Y'`, or `date_format` of the source. It is absent where
a date at the beginning of the file fits one order only (`13/01/2024`), and
about the first file of a glob only.
A path that is there is that file, also with `[`, `?` or `*` in its name.

Results keep ordered `columns` and positional `rows`, including duplicate column
names. A number is a JSON number with every digit, so `--jq` compares it by value:
`[.rows[] | select(.[1] > 500)]`. NULL is `null`, a boolean `true` or `false`, and
any other value a string, `NaN` and the infinities too. A list, a struct or a map
is its JSON in a string: select the element in SQL, or use `fromjson`. `--jq` compares an integer
exactly and a number with a fraction as a 64-bit float: compare one of more than 15 digits in SQL.
In JSONL a whole number above 18446744073709551615 is read as such a float too, and loses digits.
`meta` contains
effective limits and bounded input provenance; consistency is `best_effort`.
`meta.request_count` and `meta.bytes_transferred` are filled for an S3 read
that could be counted end to end and are `null` otherwise, including every
local read; `bytes_transferred` is what moved, never a copy of `input_bytes`.
Naming fewer columns moves fewer bytes on Parquet over S3 as well as locally:
compare the two fields to see how much a projection saved.
A timeout or interrupt adds `elapsed_ms` and `columns` to the JSON error: the
columns the statement names, empty when it names none (`SELECT *`, a full
preview, a summary).
On Parquet, `--describe` adds a `parquet` block next to the logical schema:
files read, row groups (total and the largest per file), rows, and per column
the physical type, compressed and uncompressed bytes, and whether min/max
statistics exist. Read it before writing the query: name the columns you need
rather than selecting every one, and expect a filter on a column without
statistics to read every row group. Other formats have no `parquet` block.
Only one SELECT over the registered inputs/CTEs is accepted. Data SQL does not
accept arbitrary file readers, secret introspection, writes or extensions.

Default query limits: 60 seconds, 1 GB engine memory, two threads, 1,000 result
rows (preview: 100), 8 MiB serialized rows, 1,000 examined input candidates,
10 GiB input bytes, and 10 GB spill. The candidate limit stops every operation.
The input byte limit is object size, not transfer, so it stops only what is
read end to end: a scan of CSV, JSONL or SQLite. `--tables`, `--describe` and `--explain` (not of a
SQLite file) read a catalog or a footer, and a local Parquet read takes its footer and the
projected column ranges, so neither is refused for size; the timeout, the
memory limit and the result limits bound those instead. A request that reads
every column anyway -- `--summary`, and `--preview` without `--columns` -- is
bounded on Parquet too. Result limits never reduce aggregation input.
`truncated: true` is partial output and exits 1; do not treat it as complete or
infer a continuation cursor. Explicit export writes the full result atomically,
refuses existing files, and removes incomplete output on failure. JSON mode
emits one structured error on stderr; use its code, exit_code, retry and
next_actions.

A SELECT that does not run is `DATA_INVALID` before a row is read, and its
message says what to correct and where, as a line and a column in characters:
`no column "amout" here (line 1, column 8); the tables read have "id", "amount"; did
you mean "amount"?`, `no table "ordrs" in the sources (line 1, column 15); the
tables are "data", "orders"; did you mean "orders"?`, `syntax error in the
statement` with its place and the tables, or `only one read-only SELECT runs here`.
The columns listed are those of the files the statement reads: a CTE, a subquery
or an alias can have others. `the column "o"."amout" cannot
be used here` is a column missing behind an alias, ambiguous or not grouped, and
lists the columns too. At most ten names are listed. `next_actions` names the column or
table to use when one is close. The place is left out when the engine does not
know it, and any other reason keeps the general `SQL must be one read-only
SELECT`. A statement that fails over a type or a value, also while rows are read, and reads
SQLite columns with values of several types is `DATA_INVALID` and lists these columns. Any
other failure while rows are read is `DATA_FAILED` and names neither the
value nor its column: `a row of a CSV or JSONL input cannot be read` is the file's fault,
and the SQL needs no change. Errors repeat only names made of letters, digits, `_`, `-`,
`.` and spaces, and no engine diagnostics or cells; the column names of a CSV without
a header are its first row, here as in `--describe`.

