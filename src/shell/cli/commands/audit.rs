//! `kurama audit [--since DURATION] [--json] | --watch`: the calls the audit log recorded, oldest first and read no configuration, or the activity monitor that shows them as they are appended.

use clap::{Arg, ArgAction, Command};

use crate::adapters::audit_log::{audit_file, read_log};
use crate::console::progress;
use crate::domain::functions::audit::{
    entries_since, parse_since, render_listing, unreadable_text,
};

pub fn command() -> Command {
    Command::new("audit")
        .about("List recorded calls and MCP decisions")
        .long_about(
            "List recorded calls and what kurama mcp decided about its own, oldest first.\n\n\
             The log is ~/.local/state/kurama/audit.jsonl (and audit.jsonl.1, the generation\n\
             before it). By default, agent calls, live diagnoses and MCP decisions are\n\
             logged. Set [audit] enabled to true for all audited commands or false for\n\
             none. An MCP decision records the known tool, the client if it has a name, and\n\
             allow, deny, or interrupted for an allowed call whose command did not end. The\n\
             entry of that command has the same call_id (--json). A call records the\n\
             time, the command, the API, source, database or workspace, the method and route\n\
             (only a schema template), the status, the exit code and the error code, the duration,\n\
             whether an agent ran it, exec's program (never its arguments) and the SHA-256\n\
             of db / data SQL -- never a secret, a header or a body.\n\n\
             --watch opens the activity monitor on a terminal: the calls newest first, each\n\
             new one within a second of its end, a call the [agent] policy refused in its\n\
             own color, and the command that makes the selected call again, to copy. / keeps\n\
             the calls that have what is typed: agent, a client, refused, a target.",
        )
        .arg(
            Arg::new("since")
                .long("since")
                .value_name("DURATION")
                .value_hint(clap::ValueHint::Other)
                .value_parser(parse_since)
                .help("Only the calls of the last DURATION: 30m, 12h, 7d"),
        )
        .arg(
            Arg::new("json")
                .long("json")
                .help("Print {\"entries\": [...], \"unreadable_lines\": 0} instead of the table")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new("watch")
                .long("watch")
                .help("Show the calls live on a terminal, as they are appended")
                .conflicts_with_all(["since", "json"])
                .action(ArgAction::SetTrue),
        )
}

pub fn run(since: Option<crate::domain::types::TimeDelta>, json: bool) -> anyhow::Result<()> {
    let cutoff = since.map(|duration| crate::adapters::clock::now() - duration);
    let file = audit_file()?;
    let log = read_log(&file)?;
    let entries = entries_since(log.entries, cutoff);
    if let Some(text) = unreadable_text(log.unreadable, &file.display().to_string()) {
        progress!("# {text}");
    }
    if json {
        let unreadable = log.unreadable;
        println!(
            "{}",
            serde_json::json!({ "entries": entries, "unreadable_lines": unreadable })
        );
    } else {
        print!("{}", render_listing(&entries));
    }
    Ok(())
}
