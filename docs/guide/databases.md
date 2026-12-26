# Databases

[Guide](README.md) · [日本語](databases.ja.md)

`kurama db` reads a configured database, or a SQLite file given as a path.
You do not assemble a DSN, look up a password or build a `mysql` command line
by hand.

```bash
kurama db app --tables --json
kurama db app --describe public.orders
kurama db app --preview orders --columns id --columns status --max-rows 20
kurama db app --query 'SELECT status, count(*) FROM orders GROUP BY status' --jq '.rows'
kurama db app --query 'SELECT * FROM orders WHERE id = ?' --param 42 --json
kurama db ./fixtures/app.sqlite3 --preview orders
kurama db app                     # the database explorer, on a terminal
```

On a terminal, `kurama db <DB>` with no operation opens the database
explorer:

- The left pane lists the tables and views, a page at a time. `/` filters
  the ones already fetched.
- The right pane shows the columns (`Enter`), the first rows (`p`), or the
  result of one statement you type after `s` (or edit in `$EDITOR` with `e`).
- `a` asks an AI for the statement, and `Ctrl-G` does where one is typed: type your
  question, press Enter, paste it into the AI, and paste its answer back. The
  question has the tables, their columns and types, and no row. An error goes back the
  same way. See [Terminal UI](tui.md).
- Results scroll cell by cell. `Enter` shows a cell in a box, whose last line
  says when the value goes on, and `y` / `Y` copies a whole cell or a row. `/`
  finds a column by a part of its name, and `n` goes to the next one.
- `v` draws the rows on screen as a chart: a number over a date is a line, a
  number per name is bars, and a text that repeats is counted per value. The
  selected column decides, and `←→` moves to the next one that has a chart; a
  number on its own and binary data have none. A second `v` sums up each column
  (NULLs, distinct values, minimum, maximum and spread), a third returns to the
  rows. Two values are distinct when they are shown differently, whatever the
  collation says. Text is ordered by its characters, and a SQLite column by what
  it stores. A column whose order is not known, such as intervals, arrays, an
  enum, or numbers and texts mixed in SQLite, has `-` for its minimum and
  maximum. Nothing is sent, and a chart of a cut result says how many rows it
  was drawn from.
- `c` copies the `kurama db` command that prints what is shown.

The secrets, the tunnel and the connection are opened once, before the
screen appears, and kept until it closes. Every request runs in its own
read-only transaction under `query_timeout_secs`. `Esc` stops a running
statement and keeps the SQL and the last result. Without a terminal, the same
call exits 2 (`DB_INVALID`).

<p align="center">
  <img src="../assets/kurama-db.webp" alt="The database explorer on a SQLite file: three tables and views on the left, the preview of orders on the right, READ ONLY in the header" width="100%">
</p>

```toml
[db.app]
engine = "sqlite"
path = "/absolute/path/app.sqlite3"

[db.orders]
engine = "postgresql"          # or "mysql"
host = "db.internal.example.com"
database = "app"
username = "app_reader"
password = "op://Agent/<item-id>/password"   # a reference, never the password
tls = "verify-full"            # the default; "verify-ca" does not check the host

[db.managed]                   # the two fields of one RDS managed secret
engine = "postgresql"
host = "orders.abc123.ap-northeast-1.rds.amazonaws.com"
database = "app"
username = "aws-secrets://dev/rds!cluster-abc123#username"
password = "aws-secrets://dev/rds!cluster-abc123#password"

[db.orders-dev]
engine = "mysql"
host = "rds.internal.example.com"
database = "app"
username = "op://Agent/<item-id>/username"
password = "op://Agent/<item-id>/password"
allow_write = false

[db.orders-dev.tunnel]            # reached only through a bastion
kind = "ssm"
aws_profile = "dev"
instance_name = "orders-bastion"

[db.ledger]                    # RDS, Aurora or Aurora DSQL with IAM authentication
engine = "postgresql"
host = "<cluster-id>.dsql.ap-northeast-1.on.aws"
database = "postgres"
username = "admin"

[db.ledger.iam]                # in place of password
aws_profile = "dev"
```

A read cannot write, and it cannot turn into two statements. A SQLite file
is opened read-only, and SQLite counts the statements before any of them
runs, so `SELECT 1; DROP TABLE t` never executes. A server runs the statement
in a read-only transaction. Parameters are bound, so a value is never read as
SQL. In the JSON a number is a number with all the digits of the database, so
`--jq` compares it by value; a boolean of PostgreSQL is `true` or `false`, and
any other value is a string or `null`. A table
that a SQLite file does not have is answered with the tables it has. `--schemas` and `--tables` return pages
(`--limit`, plus a cursor for the next page). `--query` is bounded by rows and
bytes, and says when it stopped. On a timeout, kurama cancels the statement
from a second connection instead of just hanging up. A server that went silent
does not hold the run: it ends `connect_timeout_secs` after the cancel, or at a
second Ctrl-C.

A database that only a bastion can reach is tunnelled through AWS Systems
Manager (SSM). kurama finds the bastion by its `Name` tag (or takes its
`instance_id`) and refuses one whose SSM agent is not online. It runs the
Session Manager plugin with the session token in the environment, not on the
command line, and ends the session and the plugin however the call finishes.
The connection goes to a local port, and the server's certificate still has to
carry the configured `host`, as on a direct connection. When it does not (a
CNAME, an alias, an IP address), kurama stops before it sends a user name and
names the host it expected. Set `host` to a name the certificate carries. If
you know the server under another name, `tls = "verify-ca"` skips the name: a
certificate for any host then passes when a trusted authority signed it. The
public web authorities are always trusted, and `ca_file` adds to them. Only the
section decides all this: `PGHOSTADDR`, `PGSSLROOTCERT` and the other variables
of `psql` change nothing here, and a command of `kurama exec` still gets them.

A user that authenticates with IAM needs no stored password.
`[db.<name>.iam]` names an AWS profile, and that profile's role signs a
token valid for fifteen minutes, which RDS, Aurora and Aurora DSQL accept as
the password. The token is made locally and is sent only to the database. The
role needs `rds-db:connect` on the database user (RDS, Aurora) or
`dsql:DbConnect` / `dsql:DbConnectAdmin` (Aurora DSQL). Without that
permission, the database refuses the login, not AWS.

Writing uses `--execute`, and two checks refuse it before a connection is
opened: the section needs `allow_write = true`, and the call needs
`--rollback` or `--commit`. Nothing prompts, except that in an agent's run `--commit`
[asks you with Touch ID](agents.md#what-you-are-asked). `--rollback` runs every
statement and keeps nothing, so you can measure a change before you make it.
A statement that would end the transaction itself, such as `COMMIT`, is
refused, and with `--rollback` so is one that MySQL commits by itself, such as
`CREATE TABLE`.
`--max-affected-rows` rolls back a statement that changes more rows than
intended, before the commit rather than after it.
The JSON on stdout says what the change left behind, also when it failed:
`meta.transaction.outcome` is `committed`, `rolled_back`, `not_committed` (the
change was not committed, but the database did not confirm the rollback) or
`unknown` (the COMMIT was sent, and the connection ended before its outcome came).
See [the guards, the bounds and what is unverified](../development/database.md).
