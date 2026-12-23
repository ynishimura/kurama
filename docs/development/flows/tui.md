# TUI

The TUI's layers (theme, layout, components, pure view/update) and the runtime of each screen.

TUI (`src/shell/tui`): `theme.rs` (colors, styles, borders), `layout.rs`
(breakpoints compact `< 100` / normal / wide `>= 140` columns, regions,
modal placement, the first row a list shows), `components/` (Header, KeyHints, Tabs, panel, ProfileTable,
DetailPane, KeyValues, OperationTable, Form, LineInput, TextView, Modal,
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
shares pure JsonShape traversal with CLI completion. Previews reuse the
parsed response and the CLI jq evaluator with a bounded output count. Progress lines and logs go
through `src/console.rs`, which holds them while the TUI owns the
terminal. Details in `docs/development/tui-testing.md`.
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
stream is a terminal (a `KURAMA_AGENT` run counts as a pipe there: no
TUI, the pipe's stdout bytes, no rewritten line), and paints every rendered
buffer before the backend diff through the pure `theme::Palette`: the
tokens as they are on a dark ground, each in its `light_counterpart` on a
light one, no color with `NO_COLOR`. Screens and components name the tokens
only; keep environment reads out of views.
`ground_query.rs` learns the ground: once raw mode is on and before the
event reader starts, `TuiSession::new` asks for the background (OSC 11) with
a device attributes request (DA1) behind it, which a terminal that ignores
the first answers at once. The first frame waits 100 ms for the answer. Until
the DA1 answer has come, or for two seconds, stdin is read as bytes by
`PendingAnswer` instead of crossterm: a slow SSH link may cut an answer anywhere,
and crossterm would make keys of a piece. Keys typed meanwhile become the events
crossterm would make of them (`key_sequence.rs`), in order, and a late answer is a
redraw. The mouse waits until then.
Each frame is one synchronized update (mode 2026), which a terminal shows
whole.
The mouse is captured unless `[tui] mouse = false` (buttons and wheel only,
modes 1000 and 1006). `leave_screen` in `terminal.rs` releases it with the
alternate screen and raw mode: from `Terminal::restore`, so on exit, on a panic
and on a failed start, from `suspend` while `$EDITOR` is open, and from
`signals.rs` on SIGTERM, SIGINT and SIGHUP, which then exits with 128 + the
signal. That listener starts with the first screen and stays for the rest of the
process: tokio never brings the default action back. A second signal, or a second
without an end because the terminal reads nothing, ends the process as it is.
Whoever gets the terminal next, the shell or `$EDITOR`, would read as typed text
what is still on its way: mouse reports sent before the terminal knew of the
release, or a late color answer. So `leave_screen` stops the event reader, asks for
the terminal's status last, and drops stdin up to the answer
(`input_in_flight.rs`), for half a second at most.
`event.rs` turns the wheel into the arrow key of its direction. A click is
looked up in the `ClickMap` (`clicks.rs`) of the frame on screen: `render`
returns it, filled by the views and components from the areas they draw into,
so no geometry is written twice, and a modal replaces the map of the screen
under it. What the click selects reaches the pure update as `Clicked(target)`,
which returns no effect: Enter and the letters act. A target carries the row at
the top of its list, which the model keeps beside the selection (`first`), so the
list, a modal's too, stays where it is under the pointer. The end of each update
takes `first` up with the selection, so rows it passed are on screen again; a new
result starts at its first cell.
