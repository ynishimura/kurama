//! The pure parts of the audit log: a URL cut to its path, the SQL fingerprint, `--since`, the listing `kurama audit` prints, and how an entry's request and outcome are worded.

use std::collections::HashMap;

use crate::domain::functions::terminal_text::safe_text;
use crate::domain::types::{TimeDelta, Timestamp};
use sha2::{Digest, Sha256};

use crate::domain::types::approval::Answer;
use crate::domain::types::audit::{AuditEntry, Decision};

/// For policy matching only. The path of `url`, without its query or fragment; a URL that does not
/// parse keeps whatever comes before the first `?` or `#`.
pub fn path_of(url: &str) -> String {
    match url::Url::parse(url) {
        Ok(url) => url.path().to_owned(),
        Err(_) => url.split(['?', '#']).next().unwrap_or_default().to_owned(),
    }
}

/// What an entry calls a target that is no section of the configuration.
pub const AD_HOC: &str = "ad-hoc";

/// How many characters of a name an entry keeps.
const NAME_CHARS: usize = 200;

/// What an entry keeps of the name of a target or a program. An agent chooses
/// them, and a long one would push older entries out of the log.
pub fn cut_name(name: &str) -> &str {
    let end = name.char_indices().nth(NAME_CHARS);
    end.map_or(name, |(end, _)| &name[..end])
}

/// The `target` of an entry: the section's name. What else an agent, or a
/// client of `kurama mcp`, wrote there is any text at all and is left out; a
/// person's is the file they opened, or a URL, which keeps no query.
pub fn target_text(target: &str, is_section: bool, agent_run: bool) -> &str {
    match (is_section, agent_run) {
        (true, _) => target,
        (false, true) => AD_HOC,
        (false, false) if target.contains("://") => {
            target.split(['?', '#']).next().unwrap_or_default()
        }
        (false, false) => target,
    }
}

/// `sha256:<hex>` of a statement: tells two runs of one SQL apart from two
/// runs of different ones without keeping either.
pub fn sql_fingerprint(sql: &str) -> String {
    let hex: String = Sha256::digest(sql.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("sha256:{hex}")
}

/// `--since`: a number followed by `s`, `m`, `h` or `d`.
pub fn parse_since(text: &str) -> Result<TimeDelta, String> {
    let error = || format!("--since takes a number and a unit (30m, 12h, 7d), got {text:?}");
    let (number, unit) = text.split_at(text.len().saturating_sub(1));
    let number: i64 = number.parse().map_err(|_| error())?;
    let seconds = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86400,
        _ => return Err(error()),
    };
    number
        .checked_mul(seconds)
        .filter(|seconds| (1..=i64::MAX / 1000).contains(seconds))
        .map(TimeDelta::seconds)
        .ok_or_else(error)
}

/// The entries at or after `cutoff`, in the order they were written.
pub fn entries_since(entries: Vec<AuditEntry>, cutoff: Option<Timestamp>) -> Vec<AuditEntry> {
    entries
        .into_iter()
        .filter(|entry| cutoff.is_none_or(|cutoff| entry.time >= cutoff))
        .collect()
}

/// What an entry did: `METHOD /path`, exec's program, the SQL fingerprint,
/// or `-`.
pub fn request_text(entry: &AuditEntry) -> String {
    if let Some(client) = &entry.client {
        return format!("client={client}");
    }
    match (
        &entry.method,
        &entry.route,
        &entry.program,
        &entry.sql_sha256,
    ) {
        (Some(method), Some(path), _, _) => format!("{method} {path}"),
        (Some(method), None, _, _) => method.clone(),
        (_, _, Some(program), _) => program.clone(),
        (_, _, _, Some(sql)) => sql.clone(),
        _ => "-".to_owned(),
    }
}

/// Says that the log is not whole; `None` when every line is an entry.
pub fn unreadable_text(lines: usize) -> Option<String> {
    match lines {
        0 => None,
        1 => Some("could not read 1 line of the audit log".to_owned()),
        _ => Some(format!("could not read {lines} lines of the audit log")),
    }
}

/// The MCP client of each call id. The log has it on the decision only, not
/// on the entry of the command the call started.
pub fn clients_by_call(entries: &[AuditEntry]) -> HashMap<String, String> {
    let named = |entry: &AuditEntry| entry.call_id.clone().zip(entry.client.clone());
    entries.iter().filter_map(named).collect()
}

/// Who made the call.
pub fn caller_text(entry: &AuditEntry) -> &'static str {
    if entry.agent { "agent" } else { "person" }
}

/// What a person can look for in an entry: who, the `client` of its MCP call,
/// the command, its target and request, and how it ended, in words and as the
/// code.
pub fn search_text(entry: &AuditEntry, client: Option<&str>) -> String {
    let ended = match outcome(entry) {
        AuditOutcome::Refused => "refused",
        AuditOutcome::Failed => "failed",
        AuditOutcome::Succeeded => "ok",
        AuditOutcome::HandedOff => "",
    };
    [
        caller_text(entry),
        &entry.command,
        &entry.target,
        &request_text(entry),
        ended,
        &outcome_text(entry),
        entry.error_code.as_deref().unwrap_or_default(),
        client.unwrap_or_default(),
    ]
    .join(" ")
    .to_lowercase()
}

/// The error code of a call the `[agent]` policy refused.
pub const POLICY_REFUSAL_CODE: &str = "AGENT_POLICY_DENIED";

/// How a call ended, as the activity monitor tells them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditOutcome {
    /// The `[agent]` policy or `kurama mcp` stopped it before anything was
    /// called.
    Refused,
    /// It ended with an exit code other than 0, or had no time to end.
    Failed,
    /// It ended with exit code 0.
    Succeeded,
    /// Its end is not this entry's to say: kurama replaced itself with the
    /// `exec` command, or `kurama mcp` started a command with an entry of its
    /// own.
    HandedOff,
}

pub fn outcome(entry: &AuditEntry) -> AuditOutcome {
    if entry.command == "mcp" {
        return match entry.decision {
            Some(Decision::Deny) => AuditOutcome::Refused,
            Some(Decision::Interrupted) => AuditOutcome::Failed,
            Some(Decision::Allow) | None => AuditOutcome::HandedOff,
        };
    }
    match (entry.error_code.as_deref(), entry.exit_code) {
        (Some(POLICY_REFUSAL_CODE), _) => AuditOutcome::Refused,
        (_, Some(0)) => AuditOutcome::Succeeded,
        (_, Some(_)) => AuditOutcome::Failed,
        (_, None) => AuditOutcome::HandedOff,
    }
}

/// The STATUS column of the monitor: `refused`, the HTTP status, `ok`,
/// `exit N`, or `exec` for a call handed to its program.
pub fn outcome_text(entry: &AuditEntry) -> String {
    if entry.command == "mcp" {
        return entry.decision.map_or("-", Decision::as_str).to_owned();
    }
    match (outcome(entry), entry.status, entry.exit_code) {
        (AuditOutcome::Refused, _, _) => "refused".to_owned(),
        (_, Some(status), _) => status.to_string(),
        (AuditOutcome::Succeeded, None, _) => "ok".to_owned(),
        (_, None, Some(code)) => format!("exit {code}"),
        (_, None, None) => "exec".to_owned(),
    }
}

/// `850ms` under a second, `1.2s` from there on.
pub fn duration_text(milliseconds: u64) -> String {
    if milliseconds < 1000 {
        format!("{milliseconds}ms")
    } else {
        format!("{:.1}s", milliseconds as f64 / 1000.0)
    }
}

/// One line per entry, oldest first: time, who, command, target, what, what the
/// person at this Mac answered, and how it ended. An agent chose some of the names, so what a terminal would
/// obey is written out.
pub fn render_listing(entries: &[AuditEntry]) -> String {
    let rows: Vec<[String; 8]> = entries
        .iter()
        .map(|entry| {
            let what = request_text(entry);
            let optional = |value: Option<String>| value.unwrap_or_else(|| "-".to_owned());
            [
                entry.time.utc_seconds(),
                caller_text(entry).to_owned(),
                entry.command.clone(),
                entry.target.clone(),
                what,
                entry.approval.map_or("-", Answer::as_str).to_owned(),
                if entry.command == "mcp" {
                    outcome_text(entry)
                } else {
                    optional(entry.status.map(|status| status.to_string()))
                },
                optional(entry.exit_code.map(|code| code.to_string())),
            ]
            .map(|cell| safe_text(&cell))
        })
        .collect();
    let header = [
        "TIME", "BY", "COMMAND", "TARGET", "REQUEST", "ASKED", "STATUS", "EXIT",
    ]
    .map(str::to_owned);
    let widths: Vec<usize> = (0..header.len())
        .map(|column| {
            std::iter::once(&header)
                .chain(&rows)
                .map(|row| row[column].chars().count())
                .max()
                .unwrap_or_default()
        })
        .collect();
    std::iter::once(&header)
        .chain(&rows)
        .map(|row| {
            let cells: Vec<String> = row
                .iter()
                .zip(&widths)
                .map(|(cell, width)| format!("{cell:width$}"))
                .collect();
            format!("{}\n", cells.join("  ").trim_end())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(minute: u32, method: Option<&str>) -> AuditEntry {
        AuditEntry {
            time: Timestamp::parse_rfc3339(&format!("2026-09-27T10:{minute:02}:00Z")).unwrap(),
            command: "api".into(),
            target: "pets".into(),
            agent: true,
            method: method.map(str::to_owned),
            route: method.map(|_| "/pets".to_owned()),
            status: Some(200),
            program: None,
            sql_sha256: None,
            exit_code: Some(0),
            error_code: None,
            duration_ms: 12,
            request_id: None,
            decision: None,
            caller_uid: None,
            client: None,
            call_id: None,
            approval: None,
        }
    }

    #[test]
    fn a_log_that_is_not_whole_says_so() {
        assert_eq!(unreadable_text(0), None);
        let text = |lines| unreadable_text(lines).unwrap();
        assert_eq!(text(1), "could not read 1 line of the audit log");
        assert_eq!(text(2), "could not read 2 lines of the audit log");
    }

    /// Two calls, of which only the first names its client.
    #[test]
    fn a_client_is_known_by_the_id_of_its_call() {
        let with = |command: &str, id: &str, client: Option<&str>| AuditEntry {
            command: command.into(),
            call_id: Some(id.into()),
            client: client.map(str::to_owned),
            ..entry(1, Some("GET"))
        };
        let entries = [
            with("mcp", "mcp-1", Some("reader")),
            with("api", "mcp-1", None),
            with("mcp", "mcp-2", None),
            with("api", "mcp-2", None),
            entry(2, Some("GET")),
        ];
        let clients = clients_by_call(&entries);
        assert_eq!(clients.len(), 1);
        assert_eq!(clients["mcp-1"], "reader");
        assert!(search_text(&entries[1], Some("reader")).contains("reader"));
    }

    /// A row stays one row, whatever an agent named its target.
    #[test]
    fn the_listing_writes_out_what_a_terminal_would_obey() {
        let named = AuditEntry {
            target: "\u{1b}[31mred\n\u{202e}\u{65e5}\u{672c}".into(),
            ..entry(1, Some("GET"))
        };
        let listing = render_listing(&[named]);
        assert_eq!(listing.lines().count(), 2, "{listing}");
        let shown = "\\u001b[31mred\\n\\u202e\u{65e5}\u{672c}";
        assert!(listing.contains(shown), "{listing}");
    }

    /// The words a person has for a call, whatever way the entry says it.
    #[test]
    fn an_entry_is_found_by_who_made_it_what_it_was_and_how_it_ended() {
        let has = |entry: &AuditEntry, words: &[&str]| {
            let text = search_text(entry, None);
            words.iter().all(|word| text.contains(word))
        };
        let read = entry(1, Some("GET"));
        assert_eq!(caller_text(&read), "agent");
        assert!(has(
            &read,
            &["agent", "api", "pets", "get /pets", "ok", "200"]
        ));
        assert!(!has(&read, &["person"]) && !has(&read, &["refused"]));
        let refused = ended(Some(3), Some(POLICY_REFUSAL_CODE), None);
        assert!(has(&refused, &["refused", "agent_policy_denied"]));
        assert!(has(&ended(Some(4), None, Some(404)), &["failed", "404"]));
        let decided = |decision| AuditEntry {
            command: "mcp".into(),
            decision: Some(decision),
            client: Some("Reader".into()),
            call_id: Some("mcp-1".into()),
            ..entry(1, None)
        };
        assert!(has(
            &decided(Decision::Deny),
            &["refused", "deny", "reader"]
        ));
        let let_through = decided(Decision::Allow);
        assert!(has(&let_through, &["allow"]) && !has(&let_through, &["ok"]));
        assert!(!has(&let_through, &["mcp-1"]), "an id is made of numbers");
        let by_hand = AuditEntry {
            agent: false,
            ..read
        };
        assert_eq!(caller_text(&by_hand), "person");
    }

    fn ended(exit_code: Option<u8>, error_code: Option<&str>, status: Option<u16>) -> AuditEntry {
        AuditEntry {
            exit_code,
            error_code: error_code.map(str::to_owned),
            status,
            ..entry(1, Some("GET"))
        }
    }

    #[test]
    fn mcp_decisions_identify_the_client_and_do_not_claim_a_child_result() {
        let mut record = serde_json::to_value(ended(None, None, None)).unwrap();
        record["command"] = "mcp".into();
        record["target"] = "call_api".into();
        record["client"] = "reader".into();
        for (decision, ended) in [
            ("allow", AuditOutcome::HandedOff),
            ("deny", AuditOutcome::Refused),
            ("interrupted", AuditOutcome::Failed),
        ] {
            record["decision"] = decision.into();
            let row: AuditEntry = serde_json::from_value(record.clone()).unwrap();
            assert_eq!(outcome_text(&row), decision);
            assert_eq!(outcome(&row), ended);
            let text = render_listing(&[row]);
            assert!(text.contains("reader") && text.contains(decision));
        }
    }

    #[test]
    fn the_outcome_tells_a_refusal_from_a_failure_with_the_same_exit_code() {
        let refused = ended(Some(3), Some(POLICY_REFUSAL_CODE), None);
        let login_needed = ended(Some(3), Some("OAUTH_LOGIN_REQUIRED"), None);
        assert_eq!(outcome(&refused), AuditOutcome::Refused);
        assert_eq!(outcome(&login_needed), AuditOutcome::Failed);
        assert_eq!(
            outcome(&ended(Some(0), None, Some(200))),
            AuditOutcome::Succeeded
        );
        assert_eq!(outcome(&ended(None, None, None)), AuditOutcome::HandedOff);
        assert_eq!(outcome_text(&refused), "refused");
        assert_eq!(outcome_text(&login_needed), "exit 3");
        assert_eq!(
            outcome_text(&ended(Some(4), Some("API_HTTP_ERROR"), Some(404))),
            "404"
        );
        assert_eq!(outcome_text(&ended(Some(0), None, None)), "ok");
        assert_eq!(outcome_text(&ended(None, None, None)), "exec");
    }

    #[rstest::rstest]
    #[case(0, "0ms")]
    #[case(999, "999ms")]
    #[case(1000, "1.0s")]
    #[case(12_345, "12.3s")]
    fn a_duration_is_in_milliseconds_under_a_second(#[case] milliseconds: u64, #[case] text: &str) {
        assert_eq!(duration_text(milliseconds), text);
    }

    #[test]
    fn the_request_is_the_method_and_path_the_program_or_the_sql_fingerprint() {
        assert_eq!(request_text(&entry(1, Some("GET"))), "GET /pets");
        let exec = AuditEntry {
            program: Some("aws".into()),
            ..entry(1, None)
        };
        assert_eq!(request_text(&exec), "aws");
        let db = AuditEntry {
            sql_sha256: Some("sha256:ab".into()),
            ..entry(1, None)
        };
        assert_eq!(request_text(&db), "sha256:ab");
        assert_eq!(request_text(&entry(1, None)), "-");
    }

    #[rstest::rstest]
    #[case("https://api.example.com/v1/items?token=secret&q=1", "/v1/items")]
    #[case("https://api.example.com/v1/items#frag", "/v1/items")]
    #[case("not a url?token=secret", "not a url")]
    fn the_path_never_keeps_the_query(#[case] url: &str, #[case] path: &str) {
        assert_eq!(path_of(url), path);
    }

    #[rstest::rstest]
    #[case("pets", true, true, "pets")]
    #[case("pets", true, false, "pets")]
    #[case("/private/x.sqlite3", false, true, "ad-hoc")]
    #[case("./x.sqlite3", false, false, "./x.sqlite3")]
    #[case("./my#1.sqlite3", false, false, "./my#1.sqlite3")]
    #[case(
        "https://api.example.com/openapi.json?sig=secret",
        false,
        false,
        "https://api.example.com/openapi.json"
    )]
    fn a_target_is_a_section_or_what_a_person_opened(
        #[case] target: &str,
        #[case] is_section: bool,
        #[case] agent_run: bool,
        #[case] text: &str,
    ) {
        assert_eq!(target_text(target, is_section, agent_run), text);
    }

    #[test]
    fn a_long_name_is_cut_between_two_characters() {
        assert_eq!(cut_name("/usr/bin/true"), "/usr/bin/true");
        assert_eq!(cut_name(&"\u{3042}".repeat(1000)), "\u{3042}".repeat(200));
    }

    #[test]
    fn the_sql_fingerprint_is_its_sha256_and_not_the_sql() {
        let fingerprint = sql_fingerprint("SELECT 1");
        assert_eq!(
            fingerprint,
            "sha256:e004ebd5b5532a4b85984a62f8ad48a81aa3460c1ca07701f386135d72cdecf5"
        );
        assert_ne!(fingerprint, sql_fingerprint("SELECT 2"));
    }

    #[rstest::rstest]
    #[case("30s", 30)]
    #[case("15m", 900)]
    #[case("2h", 7200)]
    #[case("7d", 604800)]
    fn since_takes_a_number_and_a_unit(#[case] text: &str, #[case] seconds: i64) {
        assert_eq!(parse_since(text), Ok(TimeDelta::seconds(seconds)));
    }

    #[rstest::rstest]
    #[case("")]
    #[case("h")]
    #[case("10")]
    #[case("10w")]
    #[case("0h")]
    #[case("-1h")]
    #[case("99999999999999999d")]
    fn since_refuses_anything_else(#[case] text: &str) {
        assert!(parse_since(text).is_err(), "{text}");
    }

    #[test]
    fn entries_since_keeps_the_cutoff_and_what_came_after() {
        let entries = vec![entry(1, None), entry(5, None), entry(9, None)];
        let cutoff = entries[1].time;
        let kept = entries_since(entries.clone(), Some(cutoff));
        assert_eq!(kept, entries[1..]);
        assert_eq!(entries_since(entries.clone(), None), entries);
    }

    #[test]
    fn the_listing_has_a_header_and_one_aligned_line_per_entry() {
        let asked = AuditEntry {
            approval: Some(Answer::Yes),
            ..entry(1, Some("GET"))
        };
        let listing = render_listing(&[asked, entry(2, None)]);
        let lines: Vec<&str> = listing.lines().collect();
        assert_eq!(lines.len(), 3, "{listing}");
        assert!(lines[0].starts_with("TIME"), "{listing}");
        assert!(
            lines[1].contains("agent  api      pets    GET /pets  yes    200"),
            "{listing}"
        );
        assert!(lines[2].contains(" -  "), "{listing}");
        assert_eq!(lines[1].find("pets"), lines[0].find("TARGET"));
    }
}
