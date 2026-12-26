# Files and S3

[Guide](README.md) · [日本語](data.ja.md)

## File analysis

<p align="center">
  <img src="../assets/kurama-chart.webp" alt="The data explorer on orders.csv: the result of a SQL query, five customers with their amounts, drawn as a bar chart" width="100%">
</p>

`kurama data` queries CSV, JSONL/NDJSON (gzip included) and Parquet files,
local or on S3, and local SQLite files, with an embedded DuckDB. It can inspect the schema, preview
rows, summarize columns, run read-only SQL including JOINs, and export
results to local CSV or Parquet. S3 access uses your existing AWS profile
and the same AssumeRole flow as the rest of kurama. You do not need to
install the DuckDB CLI or any DuckDB extension.

```bash
kurama data ./events.jsonl
kurama data 'https://my-bucket.s3.amazonaws.com/orders.parquet' --aws-profile ops
kurama data ./events.jsonl --query 'SELECT count(*) FROM events' --jq '.rows'
kurama data --from ./orders.csv --describe data --json
kurama data events.csv shop.db --query 'SELECT c.name, count(*) AS n FROM events e JOIN shop.customers c ON c.id = e.customer_id WHERE e.kind = $$error$$ GROUP BY c.name ORDER BY n DESC LIMIT 3'
kurama data --from ./events.jsonl --query 'SELECT count(*) FROM data' --json
kurama data --from './orders/*.parquet' --query 'SELECT sum(amount) FROM data' --json
kurama data --from 's3://my-bucket/orders.parquet' --aws-profile ops --region ap-northeast-1 --preview data --json
kurama data --from ./orders.csv --query 'SELECT * FROM data' --export ./orders.parquet
kurama agent data --json
```

One file is the table `data`, and the same table under its own name:
`FROM events` for `events.jsonl`, `FROM "order.2026-08"` for
`order.2026-08.csv`. `--tables` lists both names. Several files, as with
`./orders/*.parquet`, are the table `data` only.

Name several inputs to join them. Each is then a table of its own name only. The tables
of a SQLite file (`.db`, `.sqlite`, `.sqlite3`) are behind the name of that file, also
when it is the only input: `shop.customers` for `shop.db`. kurama copies the rows of the
tables that a request names into the DuckDB session, in one read transaction, and leaves
the file as it is. In WAL mode a program can write to the file meanwhile; with a
rollback journal, the default of SQLite, it waits until the copy ends, or fails with
`database is locked` when its own timeout is shorter. PostgreSQL and MySQL databases are for [`kurama db`](databases.md).

SQLite gives a type to each value and not to a column. A column of whole numbers is a
BIGINT, one of numbers a DOUBLE, one of texts a VARCHAR. A column that
holds several types is read as text, and the result says so (`mixed_columns` of the source
in `meta.sources`). Dates are the text that the file has.

```text
# shop.orders.amount holds values of several types and is read as text. TRY_CAST makes it a number, and NULL of what is none.
```

In the JSON a number is a number with every digit, however long, so `--jq`
compares it by value: `--jq '[.rows[] | select(.[1] > 500)]'`. A filter
compares a number with a fraction to about 15 digits: compare longer ones in
SQL. `NaN` and the infinities, which JSON has no number for, are strings. A list or a struct is
its JSON in a string; `fromjson` in a filter reads it.

S3 objects are read in the bucket's own region, which the AWS profile does
not have to name; `--region` pins it. AssumeRole still runs in the
profile's region.

Named `[data.*]` workspaces join several sources, and
`status --kind data --json` lists them without connecting. An input given
on the command line is previewed by default. With a single table,
`--describe`, `--preview` and `--summary` need no table name. Options for a CSV, such as
`--type` and `--delimiter`, are for one CSV: with several, each has its own in a workspace. `--jq`
prints a line for each result (`.rows[] | @tsv`) and keeps the exit code of a
failure.

Results have explicit row and byte limits, and a truncated result exits
with 1. On Parquet, `--describe` also shows the row groups, each column's
compressed size and whether it has min/max statistics, so you can spot a
heavy column before writing the query. The input byte limit only bounds
what an operation reads end to end, so reading the metadata of an object
larger than the limit is not refused. A SQLite file counts whole, whichever of
its tables is read.

An S3 read reports the requests it made and the bytes it transferred. On a
terminal, the elapsed seconds are shown while the engine runs, and a
timeout names the columns the query referenced. An export writes the full
result and refuses to overwrite an existing file.

Leading lines of a CSV that do not fit its columns, such as a title above the
header, are not read, and the result says how many there were:

```text
# 1 leading line of data not read: the rows that fit the columns start below. --header or --delimiter (header or delimiter in [data.*]) makes this an error.
```

`--json` has the number as `skipped_lines` of the source in `meta.sources`. For a
glob, the number is about the first file only. The note then says so, and that the
others may lose lines too.

DuckDB may also take `#` for the start of a comment: `a # b` is then read as `a `,
and a line that starts with `#` is gone. The result says so (`guessed_comment` of
the source in `meta.sources`):

```text
# "#" begins a comment in data: rows can be missing and values cut. --comment '' reads them; naming the character keeps it and ends this note (comment in [data.*]).
```

`--comment '#'` says that these are comments, and `--comment ''` that the file has
none. A line that is no row then fails the query.

`01/02/2024` is February 1st or January 2nd. DuckDB settles on one order by the
beginning of the file, mostly with the day first. When the dates there fit another
order too, the result says which one was taken (`guessed_date_format` or
`guessed_timestamp_format` of the source in `meta.sources`):

```text
# the dates of data are read as %d/%m/%Y, and could be in another order. --date-format, or --timestamp-format for one with a time, decides it and ends this note (date_format in [data.*]).
```

A path that is there is that file, also with `*`, `?` or `[` in it: `kurama data
'report[1].csv'`, which is the table `data` only. One that has a `\` as well is refused:
rename it. Any other path with `*`, `?` or `[` is a pattern, and so is an S3 URL: a key
with one of these characters is not read.

A SELECT that does not run says why, and where, before a row is read:

```text
error[DATA_INVALID]: no column "amout" here (line 1, column 8); the tables read have "id", "amount"; did you mean "amount"?
```

At most ten names are listed. An unknown table, which lists the tables, a syntax error and a statement that is not one SELECT each have
their own message. It repeats only names made of letters, digits, `_`, `-`, `.`
and spaces, so a URL in quotes never shows. The names of a CSV without a header are the
values of its first row, as `--describe` lists them.

On a terminal, `kurama data <WORKSPACE>` opens the data explorer, and so does
`--explore` after a path or an S3 URL:

```bash
kurama data lake                         # the sources of [data.lake]
kurama data ./orders.csv --explore       # one file, starting on its first rows
```

It works like the database explorer: Enter shows the columns of a source, `p`
its first rows, and `s` takes one read-only SELECT, which Enter runs. `a` copies a
question for an AI with the tables, their columns and types, and a paste of its answer
is the statement; see [Terminal UI](tui.md). `/` finds
a column of a result by a part of its name and `n` goes to the next one. `v`
draws the rows on screen as a chart, then as a summary of each column, without
reading the source again. `y` copies a cell and `Y` a row. `c` copies the
`kurama data` command that prints what is shown. A statement that does not run
stays as you typed it, with the reason under it and the cursor where it is
wrong. `Esc` stops a scan. Every
request has the limits of the command line, and a result they cut says so.

On the home screen, Enter on a Data row opens the explorer. In the S3 explorer, `d`
shows the request that opens an object. See
[configuration, limits and verification](../development/data.md).

## S3 browsing

`kurama s3 <S3>` walks a bucket with the role of an `[s3.*]` connection:

- `--list` shows one level (common prefixes and objects), or, with
  `--recursive`, every key under the prefix.
- `--search TEXT` keeps the keys that contain TEXT (case-sensitive, not a
  pattern).
- `--buckets` lists the buckets.

Each run examines at most `--max-objects` entries and says whether it is
`complete`; `--cursor` continues where it stopped. Keys are read exactly as
written. `--head` reads one object's metadata, `--preview` a bounded range
of its content, and `--search-content` the lines that contain a text in the
objects under a prefix. Contents are never written to disk.

```toml
[s3.assets]
aws_profile = "dev"
bucket = "example-assets"
prefix = "reports/"
```

```bash
kurama s3 assets --list
kurama s3 assets s3://example-assets/reports/ --search invoice --json
kurama s3 assets                  # the S3 explorer, on a terminal
kurama s3 --aws-profile dev       # the same without an [s3.*] section
kurama agent s3 --json     # operations and default bounds, no config read
kurama status --kind s3 --json    # the [s3.*] connections, nothing reached
```

`--aws-profile PROFILE` stands for a section, so no configuration is needed:
the start is the bucket list, or the TARGET that follows. kurama never picks
the profile, and an agent's run needs a section.

On a terminal, `kurama s3 <S3>` with no operation opens the S3 explorer.
On the home screen, `s` on an AWS profile opens it with that profile,
and Enter on an S3 row with its section; the row
shows the MFA session of the connection's AWS profile. The explorer starts
from the buckets, or from the `[s3.*]` bucket and prefix, and lists one
level a page at a time. It previews the first 64 KiB of an object, and `n`
reads the next range.

- `/` filters the rows already listed.
- `b` goes to a bucket or prefix by its name. When the role may not list the
  buckets, the explorer asks for one.
- `s` searches every key under the prefix, and `g` searches the lines of
  the objects. Both start from a form that names the prefix and the bound,
  show results as they arrive, and stop at `Esc`, keeping what they found.
- `d` on a CSV, JSONL or Parquet object shows the `kurama data` request that
  opens it (the same `next_actions` that `--head --json` returns), and `y`
  copies its command. Nothing runs it.

The role is assumed before the screen opens, and again only when its
credentials have less than a minute left.
