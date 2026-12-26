# `kurama db`

What the database client guarantees, where each guarantee lives, and what has
not been verified yet. The agent-facing contract is `kurama agent db
--json` and the `kurama db` chapter of `docs/agents/kurama/`; this page is
for whoever changes the code.

## The three guards

A read is guarded three times, and each guard is independent of the others.

1. **The connection cannot write.** On a server the statement runs in a
   read-only transaction (`BEGIN READ ONLY`; MySQL also sets the session
   read-only, which is what refuses DDL, because DDL commits a transaction
   implicitly and would then run read-write). A statement can turn its own
   guard off, so the guard covers exactly one statement and there is no second
   one in the connection to profit from it: the boundary that holds is the
   permissions of the database user. A SQLite database is opened with
   `read_only(true)` and `create_if_missing(false)`
   (`adapters/database/sqlite.rs`). `INSERT`, `CREATE`, `DROP`, `VACUUM`,
   `PRAGMA journal_mode`, `ATTACH` of a new file and `file:...?mode=rwc` are
   refused by SQLite itself, nothing is created on disk, and no statement the
   caller sends can lift it: `PRAGMA query_only = 0` is accepted and changes
   nothing, because the file handle is what refuses.
   A statement with a NUL in it is `DB_INVALID` naming the NUL, not an empty
   identifier: a NUL ends the C string, so SQLite would prepare the part
   before it and count the statements of something nobody wrote.
2. **One call runs one statement.** On a server the statement is prepared
   before it runs, and the server refuses a string that is two statements
   (PostgreSQL `42601`, MySQL `42000`); `sqlx::raw_sql` would run both, so no
   caller SQL goes through it. Preparing also names the columns, which is how
   an empty result still reports them. SQLite executes every statement of a
   string in one call, so `SELECT 1; DROP TABLE t` would run both.
   `adapters/database/sqlite_statements.rs` asks SQLite to prepare the SQL and
   counts the statements it finds, then finalizes them without stepping any:
   nothing runs, and more than one statement is `DB_INVALID`. A hand-written
   lexer is not used, because `;` inside a string, inside a comment and inside
   `CREATE TRIGGER ... BEGIN ... END` is not a separator and SQLite already
   knows that.
3. **A read returns rows.** The same preparation reports the columns of the
   statement. A statement with none is not a read, and `--query` refuses it
   before executing it.

The first guard is the one that matters; the other two are what stops a
statement from becoming two, and a write from arriving as a read.

A name that SQLite does not know is answered with the ones there are
(`sqlite_names.rs`): the tables of the file, or the columns of the table that
`--preview` names. A preview quotes its columns with backticks, because SQLite takes
an unknown name in double quotes for a string and returns the word as each cell. The
error of a `--query` or `--file` for a table also names the `kurama data` that joins the
file with CSV, JSONL and Parquet files (`sqlite_snapshot.rs`, `data.md`).

## The only FFI

`sqlite3_prepare_v2`, `sqlite3_finalize`, `sqlite3_column_count`,
`sqlite3_column_name`, `sqlite3_column_decltype`, `sqlite3_bind_parameter_count`,
`sqlite3_bind_parameter_name` and `sqlite3_errmsg` are
called in `sqlite_statements.rs` and nowhere else;
`tests/architecture/database.rs::only_reviewed_sqlite_entry_points_are_called` keeps it
that way. `libsqlite3-sys` is a direct dependency pinned to the version
`sqlx-sqlite` uses, so the `links` key keeps one copy of SQLite in the binary.

## Parameters

The same preparation says how many parameters the statement takes, and it does not
run with another number. The drivers do not refuse one: SQLite's takes a missing
value for NULL, PostgreSQL ignores a parameter too many, and MySQL's waits for ever
for the answer of a statement it never sent, with the locks of the earlier ones held.
`sqlite_statements.rs` asks SQLite for the placeholders; `server_parameters.rs`
compares what a server describes. PostgreSQL describes a parameter that was
declared and that the statement does not use as well, so one too many is told by the
highest `$N` of the text: one inside a string or a comment hides it.

A placeholder has no name on any engine. SQLite would take `:id`, but the driver
fails on it as if the connection had ended, and a server calls it a syntax error, so
the three answer the same `DB_INVALID` with the form that works. SQLite's `?1` and
`$1` work; a `?` beside one of them does not, because the driver counts it apart.

## Values

A prepared statement answers in the binary format on both servers, so every
type has its own reader (`postgres_decode.rs`, `mysql_decode.rs`), tested
against the bytes the two protocols document. `numeric` is read from its
base-10000 digits rather than through a decimal crate, because `NaN` and
`Infinity` are values no such crate holds. A type with no reader is
`DB_FAILED` naming the column and the type; a blank cell would be a lie.

## Stopping a statement

A server keeps running the statement after the client stops listening, so a
deadline and a SIGINT open a second connection and send `pg_cancel_backend` or
`KILL QUERY`. Only `true` from `pg_cancel_backend` confirms a stop: `false` is
PostgreSQL saying the backend could not be signalled, from a statement that
itself ran. How the statement ended is one value and not two flags that can
disagree (`StatementEnd`): the database confirmed it stopped, nobody confirmed
it, the statement ran to its end and the change was rolled back, nobody
confirmed that rollback either, or the stop came before the statement was sent. The
engine's own answer wins over the cancel's, because an engine that reported
the stop has confirmed it even when the second connection could not be opened,
and a rollback wins over both, because it says what became of the change
rather than what a cancel was told. MySQL names a stop by `max_execution_time`
only in its own error number (3024, SQLSTATE `HY000`, which means everything else
too), and a pooler that lost the server answers with a client's number for that (2006,
2013), so MySQL's failures of the connection are read off the number. A write is not bounded by `max_execution_time`, which
applies to read-only `SELECT`s: it sets `innodb_lock_wait_timeout`, which is
what a long write really waits for, and the client deadline ends the rest. Dropping the future
does not stop SQLite either: the statement keeps running and the connection
stays busy. A progress handler installed at connect time reads an
`AtomicBool`, and `wait_for_statement` sets it when the deadline passes or a
SIGINT arrives, then keeps awaiting the statement so it really ends. The
engine reports every stop as `interrupted`, so only that loop knows whether it
was a timeout or a signal, and it rewrites the failure accordingly
(`name_why_it_ended`).

Telling the server is not the whole stop. `pg_cancel_backend` and `KILL QUERY`
end the statement that is running and know nothing of the next one, and Aurora
DSQL has neither, so the canceller first sets a flag the session reads around
each prepare, of a read as well, and once more before a `COMMIT`: a cancel that
arrives while a statement is prepared finds nothing to stop, and the statement
is not sent. The cancel itself may take as long as a connection
(`connect_timeout_secs`). A change
asked to stop before its `COMMIT` was sent is rolled back, whatever the server
could be told, and the failure says that the change was rolled back. It does not
say that nothing was kept: MySQL commits a statement such as `CREATE TABLE` by
itself, with what came before it. The rollback is what happened to the change; the statement
itself ran to its end, and saying a stop was confirmed would name one nobody
made. A real DSQL cluster reported exactly that on 2026-09-21, before the three
ends were one value.

The wait after a stop has an end of its own (`Cancellation::patience`), because
a server that is gone answers nothing, and `pg_cancel_backend` says `true` for the
signal it sent, not for a backend that obeys it. A read nobody could stop is given up
at once: it leaves nothing behind, and on DSQL the only other end is DSQL's own
transaction limit. Everything else on a server has `connect_timeout_secs` once more,
and one more interrupt ends that at once. Then the connection is dropped, and
what is known of the change is how far the session had come with it: the session sets
`DbOutcome` before each step that changes it, so `NotCommitted` until the
COMMIT is sent, `Unknown` until it is answered. An answer that ends the connection
(SQLSTATE 08, 57P, 40003) says nothing of the change: it comes from a server that goes
away, or from a pooler that lost the server. A failure of a change says that it was
rolled back only once the ROLLBACK is confirmed, and it stays the failure where that
one is never answered. The document of an `execute` is
printed with it whether the change failed or not. SQLite has no such limit: it is
in this process, and all it waits for is a lock, under the limit of the call.
What kurama asks around a statement (the version of the server, the ROLLBACK
between two reads of the explorer) ends after `connect_timeout_secs` too.

The deadline is what ends a statement, and the server's own limit
(`statement_timeout`, `max_execution_time`) is a backstop one second later,
for a client that went away. Were the two the same, they would race: the
engine would stop the statement first, no cancel would be sent, and the
failure would read as an interrupt. A read that answers after its stop was
asked is not a result: MySQL answers a `KILL QUERY` or `max_execution_time`
stop of `SLEEP()` and `BENCHMARK()` with a row, as if they had finished, and
kurama cannot tell that row from a complete one, so the read fails the way
the stop was asked. A write that answers was committed before anyone asked,
and stands.

`reported()`, `quoting_of()` and the SQL the two engines disagree about are
free functions with tests in `server.rs`, so the gate covers them: the real
servers are the only thing that can say what an error means, but they need
Docker and a MySQL identifier quoted the PostgreSQL way should not need a
container to be caught.

## The tunnel

`adapters/aws/ssm_tunnel.rs` owns the one child process this feature starts.
The Session Manager websocket protocol is AWS's own plugin's job; what the file
owns is what goes wrong without it:

- **Its output is read for as long as it runs.** The plugin keeps writing
  after the line that names the port. Closing that pipe ends the plugin with a
  broken pipe, and leaving it unread eventually blocks it, so the port is read
  out of a reader the tunnel keeps and drains. A fake plugin that prints
  everything and then sleeps never shows this; the real one died before the
  first connection reached it.
- **The plugin is checked first.** Releases before 1.2.536.0 take the session
  response, token included, on their command line. `require_usable_plugin`
  returns a `PluginReady` that `OpenTunnel::open` demands, so the check cannot
  be skipped, and `commands/db.rs` runs it before AWS or 1Password is asked
  for anything.
- **The bastion has to be online.** A tag filter cannot be combined with any
  other filter, so `PingStatus == Online` is checked here rather than by the
  service. An EC2 instance that is running with a stopped agent accepts no
  session, and is a different failure from a name that matches nothing and
  from a name that matches several.
- **`localPortNumber` is not sent.** The plugin listens on a free port and
  prints `Port N opened`; choosing one here would race with whoever takes it
  between the check and the listen.
- **The certificate is verified against the configured host.** A tunnel is a
  `tunnel_port` on `ServerAccess` (`adapters/database/server_access.rs`): it
  changes where the connection goes, and the name is `database.host` either way.
  Nothing here verifies anything: sqlx hands rustls the name, taken from `host`
  while `hostaddr` is the address on PostgreSQL, and from `tls_sni_servername`
  while `host` is the address on MySQL. The address is `127.0.0.1`, where the
  plugin listens, and not `localhost`, which is `[::1]` first and so anyone who
  listens there.
  The name is sent as SNI in every mode but `disable`, which is what Aurora DSQL
  finds a cluster by. rustls checks who signed the certificate before the name in
  it, so `DbError::CertificateName` is a server whose issuer is trusted: the
  failure names the expected host, no retry answers it, and no user name was
  sent.
- **The variables of libpq are gone before the runtime starts.** sqlx reads
  `PGHOSTADDR`, `PGSSLROOTCERT`, `PGSSLCERT`, `PGSSLKEY` and `PGOPTIONS` into
  every connection and cannot unset them, so `main` removes each `PG...`
  variable while it is the only thread
  (`adapters/database/libpq_variables.rs`). `exec` keeps them for its command.
- **`ca_file` adds, and `verify-ca` trusts every public authority.** sqlx
  starts from the web authorities of `webpki-roots` and adds the file to them
  (`connector` in sqlx-core's `net/tls/tls_rustls.rs`). With `verify-ca` a
  certificate any of them issued passes for any host, so only `verify-full` says
  which server answered.
- **Nothing outlives the call.** Dropping the tunnel kills the plugin and then
  calls `TerminateSession`, which the exit waits for (`adapters/closing.rs`), on
  every path: a tunnel that opened and had nothing to carry, a session whose
  plugin could not be spawned at all -- `StartSession` has already created it by
  then -- and a run that a signal ends.
- **The plugin's own reason is kept.** Its stderr is drained into the last few
  lines, bounded, and a plugin that ends before the port opens says why in the
  failure. Without it every such failure read the same, and the hint points at
  a bastion `find_bastion` has just found online.
  `tests/real_db.rs::db_tunnel_failures_are_classified_and_close_the_session_they_opened`
  covers both that and the plugin that never becomes ready; it needs no
  database, so it runs in the gate.

## IAM authentication

`[db.<name>.iam]` takes the place of `password`. `adapters/aws/db_iam_token.rs`
signs the token; nothing is sent to AWS for it, so the only AWS call is the
AssumeRole of the profile the section names, through the executor `kurama env`
uses. `commands/db.rs` keeps the roles one call has assumed, so a tunnel and a
token under one AWS profile cost one AssumeRole.

- **Two tokens, told apart by the host.** RDS and Aurora sign `Action=connect`
  and `DBUser` for `host:port` under the service `rds-db`. Aurora DSQL signs
  `DbConnectAdmin` for the role `admin` and `DbConnect` for every other one,
  for the host alone, under `dsql`. A DSQL cluster is reached only under
  `<id>.dsql.<region>.on.aws`, which is what `names_aurora_dsql` reads --
  that shape and no other, once, when the section is loaded:
  `ServerDatabase.aurora_dsql` is what every later decision reads, and a DSQL
  host with another engine or a password is refused there. The unit tests
  compare whole tokens, as text, with what botocore prints with its clock held
  still: read back through a URL parser, a wrong encoding decodes to the right
  value. The address is written by `TokenSigner` and not read back from the
  URL, which drops a default port (443).
- **The token is signed when a connection opens.** It lives fifteen minutes
  and `--timeout` allows a day, so `ServerAccess` holds the signer and not a
  token: the connection that stops a statement signs its own.
- **What the role needs.** `rds-db:connect` on the `dbuser` ARN, or
  `dsql:DbConnect` / `dsql:DbConnectAdmin` on the cluster. AWS is never asked,
  so a missing permission is the database refusing the login.
- **One file signs.** `adapters/sigv4.rs` is the only file that names
  `aws_sigv4` (`tests/architecture/`): the request signature of `kurama api`
  and the presigned URL a token is share the identity, the settings and the
  way an error is described.
- **The token names the database, not the tunnel.** Behind a tunnel the TCP
  target is a local port, and the token is still signed for the configured
  host and port: that is the name the database checks.
- **The region is decided before anything is asked**: `iam.region`, the
  region in the host name, then the AWS profile's. A token nobody can sign is
  not worth a TOTP, and not worth the tunnel's role and session either, so
  `open_target` plans the authentication before it opens the tunnel.
- **`tests/db/rds-iam-up.sh` makes the real thing.** It ran end to end on
  2026-09-21 and the checks of the real layer ran against what it made. One stack: an RDS MySQL
  and an RDS PostgreSQL with IAM authentication on, reachable from the one
  address that ran the script and from the bastion beside them, and the
  `iam_reader` user on both. RDS certificates are signed by Amazon's RDS
  authority, which no system trust store carries, so a section names the
  bundle the script downloads as `ca_file`. `rds-iam-down.sh` removes all of
  it, with no final snapshot.
- **No IAM without TLS.** The token is a password, and MySQL takes it through
  `mysql_clear_password`, which sends it as it is. The configuration refuses
  `tls = "disable"` with `[iam]`, and the plugin is enabled for IAM only.
- **What Aurora DSQL leaves out.** A real cluster answered 0A000 to
  `SET LOCAL statement_timeout`, `pg_backend_pid()` and `pg_cancel_backend()`
  on 2026-09-21, and the first of them failed every call before its statement
  ran. For a DSQL host the driver sends none of the three: the read guard is
  `BEGIN READ ONLY` alone, which DSQL enforces (25006), and the canceller has
  no backend to name, so it opens no second connection and confirms no stop.
  A read that outlives `--timeout` there is abandoned and fails as not
  confirmed to have stopped; DSQL's own limit on a transaction is what ends
  it. An `execute` has `connect_timeout_secs` to end and be rolled back; after
  that it is `not_committed`. The isolation reported
  is `repeatable read`, the one level DSQL has.

### What holds each claim

A sentence in this chapter that says "once", "before" or "only" is a promise
about behavior, and a promise nothing tests was how this chapter came to
publish three that a changed line would have broken unnoticed. Each one names
the test that fails when it stops being true; `tests/architecture/` checks
that the test exists, and each was shown to fail against the regression it
names before it was listed.

| Claim | Held by |
| --- | --- |
| A tunnel and a token under one AWS profile assume its role once | `db_iam_behind_a_tunnel_assumes_the_shared_role_once` |
| The token's region is decided before a role, a tunnel or 1Password is asked | `db_iam_without_a_region_is_refused_before_anything_is_asked` |
| The token is signed locally and no password is read | `db_iam_signs_its_token_locally_and_reads_no_password` |
| A section with a password and `[iam]` is refused | `db_iam_and_a_password_together_are_refused_by_the_configuration` |
| A DSQL host takes PostgreSQL and IAM, nothing else | `db_aurora_dsql_host_with_a_password_is_refused_by_the_configuration` |
| Only `<id>.dsql.<region>.on.aws` is a DSQL cluster | `an_aurora_dsql_endpoint_is_told_from_every_other_database_host` |
| The token is botocore's, byte for byte, port 443 included | `db_iam_token_names_the_port_even_when_a_url_would_drop_it` |
| The cleartext plugin is on for an IAM user only | `db_server_offers_the_cleartext_plugin_to_an_iam_user_only` |
| DSQL is sent no `statement_timeout` and no `pg_backend_pid`, and reports `repeatable read` | `db_server_sends_aurora_dsql_no_setting_it_refuses` |
| A change asked to stop runs no further statement and sends no COMMIT | `db_a_change_that_was_stopped_sends_no_further_statement_and_no_commit` |
| A stop that comes before the statement leaves it unsent | `db_a_statement_stopped_before_it_runs_is_not_sent` |
| A read the server does not end is given up, also when it says it sent the stop | `db_a_read_the_server_does_not_end_is_given_up` |
| So is a change, which is `unknown` only when its COMMIT was sent | `db_a_change_the_server_does_not_end_is_given_up` |
| The document of a change that failed says what it left behind | `db_a_silent_server_ends_with_an_unknown_outcome` |
| A second interrupt ends the wait at once | `db_a_second_interrupt_ends_the_wait_at_once` |
| A wrong number of parameters changes nothing and holds no lock, on the three engines | `db_real_a_wrong_number_of_parameters_changes_and_locks_nothing` |
| Nor does it on SQLite, where the driver binds NULL | `db_sqlite_refuses_parameters_that_do_not_fit_the_placeholders` |
| A MySQL statement means what it means to any other client | `db_real_mysql_reads_a_statement_as_the_server_is_set_up` |
| `--describe` shows the keys to a user who may only read | `db_real_describe_names_every_key_to_a_user_who_may_only_read` |
| A `KILL` or a `SET` does not run as a read | `db_real_mysql_answers_what_it_names_the_columns_of_late` |
| A statement said twice sees the table as it is now | `db_real_a_statement_said_twice_sees_the_table_as_it_is_now` |
| `max_affected_rows` holds what a statement changes through others, on PostgreSQL | `db_real_postgres_holds_the_bound_against_every_row_a_statement_changes` |
| Also through a deferred trigger, and without refusing rows that refer to each other | `db_real_postgres_holds_the_bound_against_a_deferred_trigger` |
| And on SQLite | `db_sqlite_the_bound_holds_what_a_trigger_and_a_reference_change` |
| A stop while the rows are counted runs nothing further | `db_a_stop_under_a_bound_runs_nothing_further` |
| A statement whose rows nobody counts does not run under a bound | `db_a_bound_refuses_a_change_nobody_counts` |
| A read on a server reports the transaction it ran in | `db_a_read_of_a_server_names_the_transaction_it_ran_in` |
| A change rolled back after a stop says so, never that the database stopped it | `db_a_change_rolled_back_after_a_stop_nobody_confirmed_says_it_was_rolled_back` |
| A `COMMIT` that ended the connection is unknown, and a refused one is not | `db_a_commit_that_ended_the_connection_is_unknown` |
| A failure says that the change was rolled back only when the database confirmed it | `db_a_lost_rollback_keeps_the_failure_and_claims_nothing` |
| What SQLite rolled back by itself is rolled back | `db_sqlite_a_change_it_rolled_back_itself_is_rolled_back` |
| A `COMMIT` the server stopped is a rollback | `db_a_commit_the_server_stopped_is_rolled_back` |
| Only a `COMMIT` that was never answered is unknown | `db_a_commit_that_was_never_answered_is_the_only_unknown_one` |
| A read stopped while its guard opens leaves no transaction to the next read | `db_a_read_stopped_while_its_guard_opens_leaves_no_transaction` |
| The server's own limit ends one second after the client deadline | `db_server_limit_ends_after_the_client_deadline` |
| A read that answers after its stop was asked fails; a write that answers stands | `db_a_read_answered_after_its_stop_was_asked_is_not_a_result` |
| Only `true` from `pg_cancel_backend` confirms a stop | `db_postgres_cancel_false_is_not_confirmed` |

And of the tunnel:

| Claim | Held by |
| --- | --- |
| A certificate for another host is refused through a tunnel, on both engines, before a user name is sent, and `verify-ca` still accepts it | `db_tunnel_verifies_the_configured_host_name` |
| An issuer nobody trusts is not reported as a wrong name | `db_tunnel_verifies_the_configured_host_name` |
| A tunnel without `tls` verifies the host | `db_config_verifies_the_host_through_a_tunnel_unless_a_weaker_mode_is_written` |
| The connection that stops a statement verifies the host too | `db_server_cancel_verifies_the_configured_host_name` |
| No variable of libpq says where a PostgreSQL connection goes, whom it trusts or what it presents | `db_postgres_ignores_the_connection_variables_of_libpq` |

## Cells

A number is a JSON number with the digits the database gave, of any length, a NULL
is null, and any other value is a string. `CellValue`
(`src/domain/types/cell_value.rs`) holds the literal a decoder wrote and prints it as
it is, so no digit passes through a float; one that is no JSON number (`NaN`,
`Infinity`) is a string. Integers, `numeric` and the float types are numbers;
`money`, `oid` and an array are not. A boolean of PostgreSQL is a JSON boolean. SQLite types values
and not columns, so the storage class is read per cell and a text of digits stays a
string, `columns[].data_type` is the declared type (null for an expression or an
undeclared column), and `columns[].encoding` is there, as `base64`, when at least one
cell of that column came back binary. A column SQLite declares `NUMERIC` or `DECIMAL` was already
stored as a float by SQLite before kurama read it; the lost digits are lost in
the file, not in the client.

`mysql_decode.rs` corrects three things the driver says of a MySQL value. It tells
text from bytes by a flag the server also sets for every `_bin` collation, so for
`SHOW TABLES` too; the collation is what tells them apart. It calls a `TINYINT(1)`
`BOOLEAN` also when it is unsigned. And it calls a zero date NULL. The protocol leaves
out the parts of a time that are zero at the end, so the type of the column, not the
length of the value, says whether there is a time to print.

A MySQL session keeps the `sql_mode` and the time zone of its server. The driver would
set `PIPES_AS_CONCAT`, which makes `a || b` a text and not a condition, and UTC, which
makes `NOW()` another time than the one every other client stores. It also sets
`IGNORE_SPACE` in its handshake, which cannot be turned off there: a table or a column
named like a function is a syntax error where another client takes it.

`--describe` reads `pg_constraint` on PostgreSQL. `information_schema` shows a key and
a default only to the owner of the table, so to the user with SELECT alone whom the
guide recommends there was none; it joins a constraint by its name, which two tables
may share; and it has no materialized view. The columns of a key and what they refer to
are paired by position. SQLite is asked with `pragma_table_xinfo`, because
`pragma_table_info` leaves out a generated column; the internal columns of a virtual
table stay out.

MySQL names the columns of `EXPLAIN`, `SHOW CREATE TABLE`, `SHOW GRANTS` and others
only when it runs them. `names_columns_late` in `server.rs` lists the first words of
those, and their columns come with the first row. Any other statement without columns is
refused before it runs: a read-only transaction does not stop a `KILL`. A change may run
any statement, so it needs no such list: `rows::read` takes the rows and the number of
changed rows from one stream, and the columns from the first row where nothing named
them before.

## Writing

A write is refused twice before a connection is opened: the section has to say
`allow_write = true`, and the call has to say `--rollback` or `--commit`. Both
checks are in `commands/db.rs`, before `DbSession::open`, so a database nobody
meant to change is never connected to. A SQLite file named as a path builds a
connection with `allow_write: false`, so no path is ever writable. In an agent's run
`--commit` then asks the person at the Mac, with the statements and their values
(`ask_to_commit`), and only a yes opens the connection.

`DbSession::open` takes the write flag: it is what decides whether the SQLite
file is opened read-only, so the read guard and the write path cannot be the
same connection by accident. Every statement runs in one transaction, prepared
one at a time so a second statement is still refused, and one failure rolls
back all of them. `run_change` in `adapters/database/change.rs` is that
transaction on every engine: what follows what, the bound, and what is known of the
change at each step. An engine gives it a BEGIN, one statement, a COMMIT and a
ROLLBACK.

`functions/db_change.rs` keeps that true: before the connection it refuses a
statement that would keep something of a change that is rolled back. An agent may
run `--rollback` without a person, so this is what holds that limit too.

- `COMMIT` and its kind end or divide the transaction.
- `PRAGMA journal_mode`: without its journal SQLite leaves in the file what was
  already written there, and a journal in memory is gone with a killed process.
- `SET autocommit`: MySQL then commits each statement by itself.
- `ATTACH`: a second connection to the same file breaks the journal, and one to
  another file writes where no section allows it.
- With `--rollback` on MySQL, whatever MySQL may commit by itself.

It tells them by the first word, and refuses a statement when the engines read
what stands before that word differently, so none can hide a `COMMIT`. MySQL runs
a change with `autocommit = 0`: what follows a statement MySQL committed by
itself, which only `--commit` lets through, is still rolled back by a failure.

No rollback undoes a change to a MySQL table without transactions (MyISAM), a
PostgreSQL sequence, a file a statement writes (`COPY ... TO`, `INTO OUTFILE`) or
what a function does outside the database. Give an agent a user that cannot do
those.

`max_affected_rows` is checked per statement, inside the transaction, so the
rollback happens before the commit is even considered. It is a limit like the
display bounds: the section that granted `allow_write` sets it for every write it
allows, and a call may only be stricter (`DbLimits` resolves both in one place
and takes the smaller). A read reports no such bound, because none of them
applies to it.

The answer to a statement is not always the number of rows it changed: PostgreSQL
says 1 of a `WITH` that deletes a table and counts it. So under a bound each engine is
asked for its own count before and after the statement, and the larger of the answer
and the difference is held. The number PostgreSQL answers a `SELECT` with is left out: it
is the one of the rows it returned. Without a bound nothing more is sent.

A deferred constraint trigger of PostgreSQL runs at the COMMIT, after the last count.
So a change under a bound sends `SET CONSTRAINTS ALL IMMEDIATE` behind its last
statement, which runs them there: the rows they change, whichever statement left them,
are in the count of the last one, and a `--rollback` runs them too. It is not sent after
each statement, because the first of two rows that refer to each other is not valid
before the second.

| Engine | Count | What is not in it |
| --- | --- | --- |
| PostgreSQL | `pg_stat_xact_user_tables`, which has what a `WITH`, a foreign key, a trigger, a function, `EXPLAIN ANALYZE` and `CREATE TABLE AS` change | DDL; a `TRUNCATE` in a function or a `DO` block; a foreign table that a `WITH` changes; a trigger that a function defers again (`SET CONSTRAINTS ... DEFERRED`). A table that is dropped, also a temporary one, or truncated takes the rows of this session off the count |
| SQLite | `total_changes()`, with foreign keys and triggers | DDL, except the rows of a table that others refer to; the rows an `INSERT OR REPLACE` takes away |
| MySQL, Aurora DSQL | none: the answer to the statement | foreign keys, triggers, functions, DDL |

PostgreSQL counts the work and not the outcome: a row that moves to another partition
is two, a refreshed materialized view is all its rows, and a change that a function
undoes in an `EXCEPTION` block still counts. Such a statement needs a higher bound.
`TRUNCATE`, and `CALL` on MySQL, have no count at all and are refused under a bound by
`functions/db_change.rs`.

A commit whose answer never arrives is `DbFailure::CommitUnknown` and
`meta.transaction.outcome: "unknown"`: the only honest thing left to say.

## Bounds and completion

`query_timeout_secs` is at most 86,400: a deadline is `Instant + Duration`, and
a number nobody can wait out is an overflow rather than a long wait, so it is
`DB_INVALID` before anything is opened. It lives in `domain/types/limits.rs`
with every other bound external input is cut to.

`max_rows` and `max_result_bytes` cut the stream as it is read. A value longer than
what is left of `max_result_bytes` ends the result before it is copied; the driver
has it in memory already, once for a server's row and one row ahead on SQLite.
SQLite looks for the next row while a cut result is already whole, so the session
interrupts it: the close, or the next statement, would wait for it. A preview asks
SQLite for one row past its bound, so a full window is reported as
`truncated` and still exits 0: it is a window, not a partial answer. Any other
truncation prints the partial result on stdout, one error document on stderr,
and exits 1 -- including an `execute` whose `RETURNING` rows were cut. Of a change
that was committed the error is `DbFailure::ReturnedRowsCut`: raising the bound and
running it again, which is right for a read, would make the change twice.
`--schemas` and `--tables` page instead, with `--limit` and a
`meta.next_cursor` bound to the database and the listing that produced it.

## The script this was for

`tests/db/delete-account.sh` is the shape an account-deletion script over MySQL has to have,
and it is kept here because the thing worth checking is what it does not run:
no `mysql`, no `op`, no `aws`, no `nc`, no `jq`. The JSON is
printed with a shell builtin rather than `cat`, so `kurama` is the only
program on its PATH. Without `--execute` it runs every statement and rolls
back, which is how the change is measured before it is made.

On 2026-09-21 it ran twice: against the Docker MySQL, and through a real SSM
tunnel to a bastion created by `bastion.yaml` with
`KURAMA_BASTION_ENGINE=mysql`. Both times it reported two addresses and one
account, kept nothing on the measuring pass, refused a mistyped confirmation,
and committed exactly those three rows on the second.

## Against a real server

`cargo xtask db-up` starts PostgreSQL 17, PostgreSQL 18 and MySQL 8.4 in
Docker with TLS on and loads `tests/db/*.sql`;
`KURAMA_TEST_DB=1 cargo test --features test-fakes --test real_db` then runs
`tests/real_db.rs` against all three. Without the variable each test says it
did not run and returns, so the gate never needs Docker. `cargo xtask db-down`
removes them.

This is not a nicety. A fake cannot say what bytes a server sends, which quote
it reads or what it calls an error, and the first run found four defects that
every other test had passed:

- MySQL identifiers were quoted the ANSI way, so `--preview` was a syntax
  error on every MySQL table.
- MySQL errors were classified by SQLSTATE while the code matches on MySQL's
  own numbers, so an unknown table pointed at nothing and a cancelled
  statement was reported as a rejection.
- Preparing a statement a second time, to learn its column names, dropped the
  parameter declarations: PostgreSQL then inferred each parameter's type from
  where it was used and refused the text that arrived as a malformed message.
- The contract named `42883` for a parameter that needs a cast, which is only
  true once the declaration is there.

Three of the four are now prevented by shape rather than by care: preparing
happens in one function that always declares the parameters
(`tests/architecture/database.rs::a_server_statement_is_prepared_in_one_place`), the
per-engine choices of quote and error code are matches with no catch-all, so a
new engine has to answer them, and every engine the configuration names must
have a test against a real database of its kind
(`every_database_engine_has_a_real_database_test`).

## What is not verified

- The host name through a real tunnel: the certificate of the bastion's own
  PostgreSQL carries no name, so `verify-full` is only refused there. An RDS
  certificate through a Session Manager session, and Aurora DSQL through one,
  have not been tried since the name is verified.
- A private development database behind a real bastion has not been read,
  because that bastion's agent has been offline since 2026-09-19. Everything the script does was
  rehearsed against a bastion of the same shape:
  `KURAMA_BASTION_ENGINE=mysql tests/db/bastion-up.sh` puts MySQL 8.4 behind
  one, and `tests/db/delete-account.sh` -- the script the database client was
  built for -- measured and then made the change through a real Session Manager
  tunnel on 2026-09-21, with `kurama` as the only program it ran.
- MySQL's `SLEEP()` is not stopped by `KILL QUERY`: it returns 1 as if it had
  finished. The client deadline is what ends such a statement, and the
  real-database test cancels a statement that really works instead. The
  deadline path itself -- the command's deadline, the cancel, the failure it
  reports -- runs against PostgreSQL 17 (`pg_sleep`) and MySQL 8.4 (`SLEEP`)
  in the local layer of `db_server_query_deadline_exercises_cancellation`.
- The lock path (`DB_FAILED` with `retry: "read_only_retry"`) is reached when
  another process writes the file, or reads it when the change is to commit; the
  unit tests hold a file both ways.
- IAM authentication was verified against real servers on 2026-09-21: an
  Aurora DSQL cluster (both actions, every operation, a write, the guards),
  and the RDS PostgreSQL 17.9 and RDS MySQL 8.4.9 of `tests/db/rds-iam.yaml`,
  each directly under `verify-full` and through a real Session Manager tunnel
  under `verify-ca`. The MySQL runs are what prove `mysql_clear_password`,
  which no MySQL in Docker asks for. Not verified: an Aurora (non-DSQL)
  cluster, which takes the same token as RDS, and that a tunnel and a token
  under one profile cost one AssumeRole in a real run -- the one run that
  counted them lost its connection to SSM before the token was signed, so the
  unit test is what holds that.
