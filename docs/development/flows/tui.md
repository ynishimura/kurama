# TUI

The TUI's layers (theme, layout, components, pure view/update) and the runtime of each screen.

TUI (`src/shell/tui`): `theme.rs` (colors, styles, borders), `layout.rs`
(breakpoints compact `< 100` / normal / wide `>= 140` columns, regions,
modal placement, the first row a list shows), `components/` (Header, KeyHints, Tabs, panel, HomeTable,
KeyValues, OperationTable, Form, LineInput, TextView, Modal,
ResultTable, BarList, LinePlot, SummaryTable), `tea/view.rs` (what to show;
pure) and `tea/update.rs` (state; pure) for the home screen, `explorer/view.rs` and
`explorer/update.rs` for `kurama api <API>`, `database/view.rs` and
`database/update.rs` for `kurama db <DB>`, `s3/view.rs` and `s3/update.rs`
for `kurama s3 <S3>`. A screen never picks a color or a magic width itself;
`tests/architecture/` keeps these files free of I/O, clocks and logging.
`tea/runtime.rs` and `explorer/runtime.rs` redraw after an event only; the
explorer runs its effects (the description, the call through
`ApiRuntime::call`, `$EDITOR` with the terminal suspended, the clipboard,
the browser, jq) and shows their results. jq input state and panels live in
`explorer/jq_input.rs` and `jq_view.rs`; `domain/functions/jq_completion.rs`
shares pure JsonShape traversal with CLI completion. A filter, of a preview or
applied, runs in a process of its own as it does for the CLI
(`adapters/jq_process.rs`): it can use up the stack or never end, and has 5 s
of CPU time, a preview 1 s and a bounded number of outputs. The runtime holds it
as a `RunningFilter`, whose drop kills the process: when the next one starts, or
when the screen no longer waits for it. Progress lines and logs go
through `src/console.rs`, which holds them while the TUI owns the
terminal. Details in `docs/development/tui-testing.md`.
The home screen is one list. `tea/row_loader.rs` reads the facts `kurama status`
reports and the names of the files here, and `build_rows` makes a `HomeRow` of each
(`tea/rows.rs`), whatever its kind: its name, state and details, and what Enter does
to it as an `Enter`. The state is one of the plain words of `tea/row_state.rs`, or
nothing where kurama does not know; what `kurama status` calls it is in the details.
The keychain is read with `Dialogs::Off`: macOS refuses an entry that this build may
not read yet, where it would ask the person, and Enter, which uses the entry, asks.
A new kind of thing to use is one more `Kind` with its tab's
title, and one more constructor; the keys act on the `Enter`. After what
there is come the rows of `tea/connect_rows.rs`: AWS while there is no profile, and
each preset without an API; the palette has all of them. Before them comes Claude
Code while it lacks kurama's Skill, a `Kind` without a tab (`Kind::TABS`): its Enter
is `kurama agent install --offline`. `tea/home_list.rs` holds the rows, the tab, the search
and the selected `RowId`; what is shown is worked out from them each time. Only a
person changes the selected row, by moving, by Enter in the search or by using a row.
A tab or a search that does not show it highlights its own first row and leaves it
selected, and a reload takes the nearest row only when it is gone. An action of the
palette that is for no row, such as a mode, selects none. `Tab::All` leaves out the sources that an API signs in with, and the
Auth tab has them. `tea/list_keys.rs` has the keys and `tea/home_view.rs` the title,
the table, the details and the hints. The commands Enter runs are a
`Handoff::Run`: `tui/mod.rs` leaves the screen, runs them in order until one fails,
and opens the screen again with the same model. So an API without a login, or
without the key a person pastes, is `kurama login` and then `kurama api`.
`way_out::until_interrupted` runs them: SIGINT
drops their future in place of ending the process, and the list is back
([cli.md](cli.md)).
The rows are read again when an error or a note is closed, as what it asks for may be
done in another terminal by then. While `~/.aws` cannot be read, the runtime lists the
profiles it read last, and the reason is shown once. The search leaves the state out:
it changes, and a search that is kept would lose the row.
The home screen connects a provider with the functions of `kurama preset setup`, so
a preset needs no code here. `tea/connect_rows.rs` lists the catalog, and
`tea/add_provider.rs` is the dialog: after every answer it asks
`tea/provider_writer.rs` for a plan of all of them (`plan_against_file`,
`check_plan`), which is the next question, an answer to change, or the TOML. The
runtime holds the checked sections until `Ctrl-S` saves them (not Enter: the one that
gave the last answer may be held or come twice), and `ConfigFile::save` refuses a
file that changed since. The configuration is then read again, and with
it the rows. The plan reads config.toml, looks for `op` on `PATH` and starts
nothing. A key pasted there is drawn as dots and stays in the model: its `Debug`
leaves it out, and the plan and the effects get `keychain://<auth>` in its place.
`Ctrl-S` then tries it on the request thread (`TuiEffect::TryKey`, stopped by
`Esc`) with `src/shell/key_proof.rs`, as the command line does, before
`SaveProvider` keeps it and writes the sections; one the provider refuses is
cleared and asked for again with the other answers kept. A first character of a
key or of a reference looks the same, so a reference is shown from its `://` on.
A paste presses no Enter: `terminal.rs` has the terminal mark one (bracketed
paste, off again wherever it is given back), and `run_application` types it as
characters, its line ends included, for every input alike, and leaves out the
frames between them. What they mean is the
input's to say: a key of two lines is refused, a statement of two lines runs.
Where a paste is not typed (`TuiApplication::types_pastes`) it comes whole, as
`Event::Paste`: its characters would be keys, and one of them quits. The explorers of
tables and of an API take it as the answer of an AI, and the other screens drop it.
`ask_box.rs` is the box of the question, which both share: `database/ask.rs` and
`explorer/ask.rs` say what goes with it and what an answer changes, both pure. The box
asks for an `AskEffect` (look for the AIs, give one the prompt, stop), which
`ask_runtime.rs` runs on a request thread beside the loop of either explorer; its
`AskNews` are the AIs, each second, and the answer. `src/adapters/ask_ai/` looks for the
AIs when the box opens and asks one: `ollama.rs` over HTTP, `program.rs` for `claude`,
`codex` and the command of `[tui] ask`, whose arguments `mod.rs` has. A program gets the
prompt on stdin, a few named variables, an empty directory and a process group, which is
killed when it has ended, after `ASK.answer_secs`, and when the thread is dropped (`Esc`, a
paste, the end of the screen). Ollama cuts a prompt that is longer than the context of the
model without a word, so `domain/functions/model_context.rs` writes a shorter one and asks
for a context that has room for it and the answer. The box keeps the AI that it named: one
that is found later does not take its place while it is open, and Enter does nothing
before one is named or none is found. `AskBox::goes_to` is where the question goes in each
step, so what the box tells is what is sent there, or copied.
`domain/functions/ask_prompt.rs` writes the text from names and types alone (a
`JsonShape` has samples of the response, which it leaves out; `describe_rejection` keeps
of the message of a database only the words of the statement and those that it knows),
and `domain/functions/pasted_answer.rs` finds the code in an answer. The columns are read
while the question is typed, as one request (`DbAsk::Columns`) of a `describe` for each
table. For files that opens the source of the table alone, so one that is gone keeps no
other back; its reason is in the box, and the next question reads it again.
Between two events that wait nothing is drawn either: `run_application` looks at the
next one (`EventHandler::peek`), so keys that are held end with the last one however
long a frame takes. A frame left out is owed (`Terminal::owes_a_frame`) and drawn as
soon as nothing waits, or once the one on screen is 100 ms old: keys that come faster
than they are applied are seen meanwhile. A click and the wheel are looked up in the
frame on screen, so an owed one is drawn before them and none is left out while they
are handled; only a wheel that turns on stays on the pane it is on.
The same screen connects AWS, from the start URL of an IAM Identity Center to profiles
in `~/.aws/config`. `tea/connect_aws.rs` is the dialog, a `Step` at a time;
`tea/aws_connector.rs` does what it asks for; `tea/role_picker.rs` is the list of the
roles. `parse_start_url` (`domain/functions/start_url.rs`) reads the region where the
URL has it; else `find_portal` (`src/adapters/profile/role_profiles.rs`) takes the one
of an `[sso-session]` with that URL, or the person is asked. No other region is ever
tried: a refused sign-in brings the question back with the answer, and a login that
cannot be kept (`StsError::LoginNotKept`) is said as it is. For the sign-in the
screen is left with `Handoff::ConnectAws`, which ends in the `ensure_sso_login` of
[cli.md](cli.md), without a profile. The accounts and then the roles, five accounts at
a time, are read with that login by `src/adapters/aws/sso_accounts.rs`; the list opens
with the first roles and grows, counts the accounts that could not be read, and signs in
again on `Ctrl-R`, as the preview does. Text of the portal is data: a role AWS would not take is
left out, an account's name is cleaned for the screen, and `PortalRole::profile_name`
keeps letters and digits of it, so none can add a line to the file. `plan_role_profiles`
makes the sections from the files as they are after the choice, under names that no
header, however it is written, and no `sso_session` has; what it would write is read
again first, and refused (`WriteError::Refused`) where a section is there twice or a new
profile is not. The preview shows the sections and `Ctrl-S` appends them through the
`EditedFile` that config.toml is saved with (`src/adapters/edited_file.rs`). When the
session got another name than the one that was signed in to, `move_login_file` takes the
login along.
The database explorer (`database/runtime.rs`) is the one screen whose
requests do not hold it: a spawned task owns the connection and the
tunnel, takes one request at a time over a channel, and the screen reads
the answer on the next key or tick, so `Esc` can stop a statement. Before
the screen opens, `database/mod.rs` resolves the secrets, the tunnel and
the first connection through `src/shell/db_connection.rs`, which the CLI
shares with it (with the deadline-and-stop wait), so a failure there is
the CLI's `error[CODE]`. Each request re-arms the stop flag and ends with
`DbSession::end_request`, which rolls a server's read guard back; the next
read opens it again.
`terminal.rs` checks every entry point for interactive streams and
`TERM != dumb`, is the one file outside the adapters that asks whether a
stream is a terminal (an agent's run counts as a pipe there: no
TUI, the pipe's stdout bytes, no rewritten line), and paints every rendered
buffer before the backend diff through the pure `theme::Palette`: the
tokens as they are on a dark ground, each in its `light_counterpart` on a
light one, no color with `NO_COLOR`. Screens and components name the tokens
only; keep environment reads out of views.
`terminal_query.rs` is the one place that asks the terminal something and reads
its answer from stdin: a question with a status request (DSR 5) behind it, read
up to the answer to the latter, which practically every terminal gives, or for two
seconds; a signal does not end the wait. It is used twice, never while the event
reader polls. The first screen of a process asks for the background (OSC 11)
before the reader exists and before the mouse is captured; keys typed until the
answer are dropped, and an answer later than two seconds arrives as keys. Leaving
a screen that captured the mouse asks nothing but the status and drops what comes
back.
Each frame is one synchronized update (mode 2026), which a terminal shows
whole.
The mouse is captured unless `[tui] mouse = false` (buttons and wheel only,
modes 1000 and 1006). `leave_screen` in `terminal.rs` releases it with the
alternate screen and raw mode: from `Terminal::restore`, so on exit, on a failed
start and on a signal, which drops the screen (`way_out.rs`, [cli.md](cli.md)),
from `suspend` while `$EDITOR` is open, and from the hook of a panic, whose
message is then read in the shell. A terminal that
reads nothing any more is given up on two seconds after a signal.
`q` and Ctrl-C end a screen within a second whatever it waits for, and `Esc` stops
the request whose box or row says so: every request runs beside the event loop,
one of the home screen or the API explorer on a `RequestThread`.
Whoever gets the terminal next, the shell or `$EDITOR`, would read as typed text
the mouse reports sent before the terminal knew of the release. So `leave_screen`
stops the event reader first and asks for the status last. With `mouse = false`
there are no reports, and nothing is asked.
The mouse is looked up in the `ClickMap` (`clicks.rs`) of the frame on screen:
`render` returns it, filled by the views and components from the areas they draw
into, so no geometry is written twice, and a modal replaces the map of the screen
under it. What it finds reaches the pure update as `Clicked(target)`. The wheel is
on a `Pane`: the update gives it the keys, as a click there does, and then the
arrow key of the wheel's direction, which may read more rows as the key does. Only
what scrolls is added as a pane. A click returns no effect: Enter and the letters
act. A chart and a summary offer none. A target carries the row at the top of its
list, which the model keeps beside the selection (`first`), so the list, a modal's
too, stays where it is under the pointer. The end of each update takes `first` up
with the selection, so rows it passed are on screen again; a new result starts at
its first cell.
