//! The log subscriber: `tracing` events as lines on stderr, plain or JSON,
//! for the targets and levels a `RUST_LOG`-style filter names.
//!
//! Spans are never enabled, so a line carries its own fields and nothing of
//! the caller's. Records of the `log` crate are not bridged.

use std::fmt::{self, Write as _};

use crate::domain::types::Timestamp;
use serde_json::{Map, Value};
use tracing::field::{Field, Visit};
use tracing::level_filters::LevelFilter;
use tracing::{Event, Level, Metadata, Subscriber, span};

/// `kurama=debug,hyper=trace`: a level per target prefix, the longest prefix
/// deciding. A bare level covers every target, a bare target is `trace`, and a
/// target no directive covers is off. With no directive at all, every target
/// logs its errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogFilter {
    /// Longest target first, so the first match is the most specific.
    directives: Vec<(String, LevelFilter)>,
}

/// What the modules of the AWS SDK begin with.
const AWS_SDK: &str = "aws_";

impl LogFilter {
    /// The filter, and the directives left out of it because their level is
    /// not one: a misspelled level must not read as "nothing was logged".
    pub fn parse(text: &str) -> (Self, Vec<String>) {
        let mut directives = Vec::new();
        let mut ignored = Vec::new();
        for directive in text.split(',').map(str::trim) {
            let parsed = match directive.split_once('=') {
                _ if directive.is_empty() => continue,
                // A span or field filter (`target[span{field=value}]=level`)
                // is not read: there are no spans here.
                _ if directive.contains(['[', ']']) => None,
                Some(("", _)) => None,
                // `kurama=` and a bare `kurama` both ask for all of it.
                Some((target, "")) => Some((target, LevelFilter::TRACE)),
                Some((target, level)) => level.parse().ok().map(|level| (target, level)),
                None => Some(match directive.parse() {
                    Ok(level) => ("", level),
                    Err(_) => (directive, LevelFilter::TRACE),
                }),
            };
            match parsed {
                Some((target, level)) => {
                    // A target named twice has the level it was given last.
                    directives.retain(|(earlier, _)| earlier != target);
                    directives.push((target.to_string(), level));
                }
                None => ignored.push(directive.to_string()),
            }
        }
        if directives.is_empty() {
            directives.push((String::new(), LevelFilter::ERROR));
        }
        directives.sort_by_key(|(target, _)| std::cmp::Reverse(target.len()));
        (Self { directives }, ignored)
    }

    fn allows(&self, metadata: &Metadata<'_>) -> bool {
        // What the AWS SDK got and parsed, which holds secrets it has no mark
        // for: the device code of a sign-in.
        if *metadata.level() == Level::TRACE && metadata.target().starts_with(AWS_SDK) {
            return false;
        }
        self.directives
            .iter()
            .find(|(target, _)| metadata.target().starts_with(target.as_str()))
            .is_some_and(|(_, level)| metadata.level() <= level)
    }

    fn most_verbose(&self) -> LevelFilter {
        self.directives
            .iter()
            .map(|(_, level)| *level)
            .max()
            .unwrap_or(LevelFilter::OFF)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    /// `<time> <LEVEL> <message> <field>=<value>...`, colored when `ansi`.
    Plain { ansi: bool },
    /// One object per line, with the module path in `target` and the source
    /// location, so a line points at where it was written.
    Json,
}

/// Writes each enabled event as one line through `write`.
pub struct LogSubscriber<W> {
    filter: LogFilter,
    format: LogFormat,
    write: W,
}

impl<W> LogSubscriber<W> {
    pub fn new(filter: LogFilter, format: LogFormat, write: W) -> Self {
        Self {
            filter,
            format,
            write,
        }
    }
}

impl<W: Fn(&[u8]) + Send + Sync + 'static> Subscriber for LogSubscriber<W> {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        // An event, or the question `tracing::enabled!` asks before one is
        // built (sqlx asks it): only a span is refused.
        !metadata.is_span() && self.filter.allows(metadata)
    }

    fn max_level_hint(&self) -> Option<LevelFilter> {
        Some(self.filter.most_verbose())
    }

    fn event(&self, event: &Event<'_>) {
        (self.write)(write_line(self.format, crate::adapters::clock::now(), event).as_bytes());
    }

    // `enabled` refuses every span, so nothing is kept for one.
    fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
        span::Id::from_u64(1)
    }
    fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
    fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
    fn enter(&self, _: &span::Id) {}
    fn exit(&self, _: &span::Id) {}
}

fn write_line(format: LogFormat, time: Timestamp, event: &Event<'_>) -> String {
    let time = timestamp(time);
    let metadata = event.metadata();
    match format {
        LogFormat::Plain { ansi } => {
            let mut line = if ansi {
                format!("{DIM}{time}{RESET} ")
            } else {
                format!("{time} ")
            };
            let (color, level) = level_label(*metadata.level());
            if ansi {
                let _ = write!(line, "{color}{level}{RESET} ");
            } else {
                let _ = write!(line, "{level} ");
            }
            let mut fields = PlainFields {
                line: &mut line,
                ansi,
                first: true,
            };
            event.record(&mut fields);
            line.push('\n');
            line
        }
        LogFormat::Json => {
            let mut fields = JsonFields(Map::new());
            event.record(&mut fields);
            let mut line = Map::new();
            line.insert("timestamp".into(), time.into());
            line.insert("level".into(), metadata.level().as_str().into());
            line.insert("fields".into(), Value::Object(fields.0));
            line.insert("target".into(), metadata.target().into());
            if let Some(file) = metadata.file() {
                line.insert("filename".into(), file.into());
            }
            if let Some(number) = metadata.line() {
                line.insert("line_number".into(), number.into());
            }
            // serde_json spells out the C0 controls; DEL and the C1 controls
            // are the ones left that a terminal showing the line would act on.
            let mut text = String::new();
            for character in Value::Object(line).to_string().chars() {
                match character {
                    '\u{7f}'..='\u{9f}' => {
                        let _ = write!(text, "\\u{:04x}", character as u32);
                    }
                    _ => text.push(character),
                }
            }
            text.push('\n');
            text
        }
    }
}

fn timestamp(time: Timestamp) -> String {
    time.utc_micros()
}

const RESET: &str = "\x1b[0m";
const DIM: &str = "\x1b[2m";
const ITALIC: &str = "\x1b[3m";

/// The color and the label of a level, the label padded to five columns.
fn level_label(level: Level) -> (&'static str, &'static str) {
    match level {
        Level::TRACE => ("\x1b[35m", "TRACE"),
        Level::DEBUG => ("\x1b[34m", "DEBUG"),
        Level::INFO => ("\x1b[32m", " INFO"),
        Level::WARN => ("\x1b[33m", " WARN"),
        Level::ERROR => ("\x1b[31m", "ERROR"),
    }
}

/// The message as it reads, then each field as `name=value` in `Debug` form.
struct PlainFields<'a> {
    line: &'a mut String,
    ansi: bool,
    first: bool,
}

impl Visit for PlainFields<'_> {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.record_debug(field, &format_args!("{value}"));
        } else {
            self.record_debug(field, &value);
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if !std::mem::take(&mut self.first) {
            self.line.push(' ');
        }
        let name = field.name();
        if name != "message" {
            let name = name.strip_prefix("r#").unwrap_or(name);
            if self.ansi {
                let _ = write!(self.line, "{ITALIC}{name}{RESET}{DIM}={RESET}");
            } else {
                let _ = write!(self.line, "{name}=");
            }
        }
        // A value recorded with `%` is written as it reads, like the message:
        // both may carry text kurama did not write.
        let _ = write!(TerminalSafe(self.line), "{value:?}");
    }
}

/// A message or a value is written as it reads, so every control character
/// but a tab is spelled out instead of sent to the terminal, the two that
/// would end the line among them: one event is one line, whatever a remote
/// side put in the text.
struct TerminalSafe<'a>(&'a mut String);

impl fmt::Write for TerminalSafe<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for character in text.chars() {
            match character {
                '\n' => self.0.push_str("\\n"),
                '\r' => self.0.push_str("\\r"),
                '\t' => self.0.push('\t'),
                '\0'..='\u{1f}' | '\u{7f}' => write!(self.0, "\\x{:02x}", character as u32)?,
                '\u{80}'..='\u{9f}' => write!(self.0, "\\u{{{:x}}}", character as u32)?,
                _ => self.0.push(character),
            }
        }
        Ok(())
    }
}

/// Numbers, booleans and strings keep their JSON type; anything else is its
/// `Debug` text.
struct JsonFields(Map<String, Value>);

impl JsonFields {
    fn insert(&mut self, field: &Field, value: impl Into<Value>) {
        self.0.insert(field.name().to_string(), value.into());
    }
}

impl Visit for JsonFields {
    fn record_f64(&mut self, field: &Field, value: f64) {
        self.insert(field, value);
    }
    fn record_i64(&mut self, field: &Field, value: i64) {
        self.insert(field, value);
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.insert(field, value);
    }
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.insert(field, value);
    }
    fn record_str(&mut self, field: &Field, value: &str) {
        self.insert(field, value);
    }
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        // `format!` would panic on a `Debug` that fails; a log line is not
        // worth the command.
        let mut text = String::new();
        let _ = write!(text, "{value:?}");
        self.insert(field, text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// What `emit` logs through a subscriber with this filter and format, with
    /// each line's timestamp replaced by `<time>`.
    fn logged(filter: &str, format: LogFormat, emit: impl FnOnce()) -> String {
        let captured = Arc::new(Mutex::new(Vec::new()));
        let sink = captured.clone();
        let subscriber =
            LogSubscriber::new(LogFilter::parse(filter).0, format, move |bytes: &[u8]| {
                sink.lock().unwrap().extend_from_slice(bytes)
            });
        tracing::subscriber::with_default(subscriber, emit);
        let output = String::from_utf8(captured.lock().unwrap().clone()).unwrap();
        without_timestamps(&output)
    }

    fn without_timestamps(output: &str) -> String {
        let mut text = String::new();
        let mut rest = output;
        while let Some(end) = rest.find('Z') {
            let start = rest[..end].rfind(['"', 'm', '\n']).map_or(0, |at| at + 1);
            let candidate = &rest[start..=end];
            if Timestamp::parse_rfc3339(candidate).is_some() && candidate.len() == 27 {
                text.push_str(&rest[..start]);
                text.push_str("<time>");
            } else {
                text.push_str(&rest[..=end]);
            }
            rest = &rest[end + 1..];
        }
        text + rest
    }

    fn emit_one_of_each() {
        tracing::info!("plain message");
        tracing::warn!(
            count = 3,
            name = "x",
            shown = %"y",
            debugged = ?Some(1),
            flag = true,
            ratio = 1.5,
            big = u64::MAX,
            negative = -5i64,
            "the message {}",
            7
        );
        tracing::debug!(r#type = "keyword", "raw name");
        tracing::error!("escape \x1b[31m bell \x07 c1 \u{85} tab\t.");
        tracing::info!(only = 1);
        tracing::trace!("finest");
    }

    #[test]
    fn log_filter_takes_the_most_specific_target_and_is_off_elsewhere() {
        let lines = logged(
            "kurama=warn,kurama::shell=trace,other=info",
            LogFormat::Plain { ansi: false },
            || {
                tracing::trace!("this module is under kurama::shell");
                tracing::info!(target: "kurama::adapters::x", "below warn");
                tracing::warn!(target: "kurama::adapters::x", "at warn");
                tracing::info!(target: "other", "other at info");
                tracing::debug!(target: "other", "other below info");
                tracing::error!(target: "hyper", "no directive names hyper");
            },
        );
        assert_eq!(
            lines,
            "<time> TRACE this module is under kurama::shell\n\
             <time>  WARN at warn\n\
             <time>  INFO other at info\n"
        );
    }

    #[test]
    fn the_messages_of_the_aws_sdk_are_not_logged() {
        // At `trace` it writes the answers it got, codes and tokens among them.
        let log = |target_named: &str| {
            logged(target_named, LogFormat::Plain { ansi: false }, || {
                tracing::trace!(target: "aws_smithy_runtime::client::orchestrator", "an answer");
                tracing::trace!(target: "aws_sigv4::http_request::sign", "a request");
                tracing::debug!(target: "aws_smithy_runtime::client::orchestrator", "a step");
                tracing::trace!("ours");
            })
        };
        assert_eq!(log("trace"), "<time> DEBUG a step\n<time> TRACE ours\n");
        assert_eq!(log("aws_smithy_runtime"), "<time> DEBUG a step\n");
    }

    #[test]
    fn log_filter_reads_a_bare_level_a_bare_target_and_skips_what_names_no_level() {
        assert_eq!(
            LogFilter::parse("debug"),
            (
                LogFilter {
                    directives: vec![(String::new(), LevelFilter::DEBUG)]
                },
                vec![]
            )
        );
        assert_eq!(
            LogFilter::parse(" kurama , hyper=WARN ,, x=loud, y=off, =debug, z="),
            (
                LogFilter {
                    directives: vec![
                        ("kurama".into(), LevelFilter::TRACE),
                        ("hyper".into(), LevelFilter::WARN),
                        ("y".into(), LevelFilter::OFF),
                        ("z".into(), LevelFilter::TRACE),
                    ]
                },
                vec!["x=loud".to_string(), "=debug".to_string()]
            )
        );
        // A target named twice has the level it was given last, and a span
        // filter is named as left out.
        assert_eq!(
            LogFilter::parse("kurama=debug,info,kurama=warn,debug,x[span]=trace"),
            (
                LogFilter {
                    directives: vec![
                        ("kurama".into(), LevelFilter::WARN),
                        (String::new(), LevelFilter::DEBUG),
                    ]
                },
                vec!["x[span]=trace".to_string()]
            )
        );
        // Nothing usable is not silence: errors are still worth a line.
        for nothing in ["", "x=loud"] {
            assert_eq!(
                LogFilter::parse(nothing).0,
                LogFilter {
                    directives: vec![(String::new(), LevelFilter::ERROR)]
                }
            );
        }
        assert_eq!(
            LogFilter::parse("a=info,b=debug").0.most_verbose(),
            LevelFilter::DEBUG
        );
        let everything = logged("trace", LogFormat::Plain { ansi: false }, || {
            tracing::trace!(target: "anything::at::all", "seen");
        });
        assert_eq!(everything, "<time> TRACE seen\n");
    }

    #[test]
    fn log_plain_line_is_time_level_message_then_fields() {
        assert_eq!(
            logged("trace", LogFormat::Plain { ansi: false }, emit_one_of_each),
            "<time>  INFO plain message\n\
             <time>  WARN the message 7 count=3 name=\"x\" shown=y debugged=Some(1) flag=true ratio=1.5 big=18446744073709551615 negative=-5\n\
             <time> DEBUG raw name type=\"keyword\"\n\
             <time> ERROR escape \\x1b[31m bell \\x07 c1 \\u{85} tab\t.\n\
             <time>  INFO only=1\n\
             <time> TRACE finest\n"
        );
    }

    /// What an HTTP error body or an OAuth error description may hold reaches
    /// a log line through `%`: it can neither drive the terminal nor start a
    /// line of its own. A `?` value was escaped by `Debug` already.
    #[test]
    fn log_plain_line_spells_out_control_characters_in_values_and_messages() {
        let remote = "denied\x1b[2J\x07\x0b\0\r\n2026-01-01T00:00:00.000000Z  INFO forged";
        let lines = logged("trace", LogFormat::Plain { ansi: true }, || {
            tracing::warn!(reason = %remote, quoted = ?remote, "token endpoint said {remote}");
        });
        let spelled = "denied\\x1b[2J\\x07\\x0b\\x00\\r\\n2026-01-01T00:00:00.000000Z  INFO forged";
        assert_eq!(
            lines,
            format!(
                "\x1b[2m<time>\x1b[0m \x1b[33m WARN\x1b[0m token endpoint said {spelled} \
                 \x1b[3mreason\x1b[0m\x1b[2m=\x1b[0m{spelled} \
                 \x1b[3mquoted\x1b[0m\x1b[2m=\x1b[0m{remote:?}\n"
            )
        );
        assert_eq!(lines.matches('\n').count(), 1, "{lines:?}");
    }

    #[test]
    fn log_plain_line_on_a_terminal_colors_the_level_and_dims_the_time() {
        let lines = logged("trace", LogFormat::Plain { ansi: true }, || {
            tracing::warn!(count = 3, "colored");
        });
        assert_eq!(
            lines,
            "\x1b[2m<time>\x1b[0m \x1b[33m WARN\x1b[0m colored \x1b[3mcount\x1b[0m\x1b[2m=\x1b[0m3\n"
        );
    }

    #[test]
    fn the_subscriber_reports_the_most_verbose_filter_and_preserves_json_numbers() {
        let subscriber = LogSubscriber::new(
            LogFilter::parse("a=info,b=debug").0,
            LogFormat::Json,
            |_: &[u8]| {},
        );
        assert_eq!(subscriber.max_level_hint(), Some(LevelFilter::DEBUG));
        let line = logged("info", LogFormat::Json, || {
            tracing::info!(bytes = u64::MAX, ratio = 1.5_f64);
        });
        let event: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(event["fields"]["bytes"].as_u64(), Some(u64::MAX));
        assert_eq!(event["fields"]["ratio"].as_f64(), Some(1.5));
    }

    #[test]
    fn log_json_line_names_the_module_and_the_source_line() {
        let mut number = 0;
        let lines = logged("trace", LogFormat::Json, || {
            number = line!() + 1;
            tracing::warn!(count = 3, name = "x", shown = %"y", flag = true, "the message {}", 7);
        });
        assert_eq!(
            lines,
            format!(
                "{{\"timestamp\":\"<time>\",\"level\":\"WARN\",\
                 \"fields\":{{\"message\":\"the message 7\",\"count\":3,\"name\":\"x\",\"shown\":\"y\",\"flag\":true}},\
                 \"target\":\"kurama::shell::cli::log_subscriber::tests\",\
                 \"filename\":\"src/shell/cli/log_subscriber.rs\",\"line_number\":{number}}}\n"
            )
        );
    }

    /// serde_json leaves DEL and the C1 controls as they are, and a terminal
    /// showing the line would act on them.
    #[test]
    fn log_json_line_spells_out_the_controls_serde_json_leaves() {
        let lines = logged("trace", LogFormat::Json, || {
            tracing::warn!(reason = %"a\x1b[2J\u{9b}2J\x7f\n", "said");
        });
        assert!(
            lines.contains(r#""fields":{"message":"said","reason":"a\u001b[2J\u009b2J\u007f\n"}"#),
            "{lines}"
        );
        let line: Value = serde_json::from_str(lines.trim_end()).unwrap();
        assert_eq!(line["fields"]["reason"], "a\x1b[2J\u{9b}2J\x7f\n");
    }

    /// sqlx asks `tracing::enabled!` before it builds a statement or a notice
    /// line. The question is not a span, and it is answered by the filter.
    #[test]
    fn log_filter_answers_the_question_whether_a_target_is_enabled() {
        let mut answers = Vec::new();
        logged(
            "sqlx=info,kurama=off",
            LogFormat::Plain { ansi: false },
            || {
                answers = vec![
                    tracing::enabled!(target: "sqlx::postgres::notice", tracing::Level::INFO),
                    tracing::enabled!(target: "sqlx::postgres::notice", tracing::Level::DEBUG),
                    tracing::enabled!(target: "hyper", tracing::Level::ERROR),
                    tracing::enabled!(tracing::Level::ERROR),
                ];
            },
        );
        assert_eq!(answers, [true, false, false, false]);
        let spans = logged("trace", LogFormat::Plain { ansi: false }, || {
            let span = tracing::info_span!("never kept");
            assert!(span.is_disabled());
            span.in_scope(|| tracing::info!("inside"));
        });
        assert_eq!(spans, "<time>  INFO inside\n");
    }

    #[test]
    fn log_timestamp_is_utc_with_microseconds() {
        let time = Timestamp::from_timestamp(1_800_000_000, 4_000).unwrap();
        assert_eq!(timestamp(time), "2027-01-15T08:00:00.000004Z");
    }
}
