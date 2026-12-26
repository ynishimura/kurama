//! Process bootstrap for commands that need configuration: load `config.toml`
//! and initialize logging.
//!
//! `init`, `agent` and `unset` skip this (see `CliCommand::needs_bootstrap`):
//! they work without a configuration, and beside a broken one.

use anyhow::Result;
use tracing::debug;

use super::log_subscriber::{LogFilter, LogFormat, LogSubscriber};
use crate::adapters::config::Config;
use crate::adapters::credential_store;

pub async fn bootstrap() -> Result<Config> {
    let config = Config::load().await?;
    init_tracing(&config);
    debug!("Starting kurama v{}", env!("CARGO_PKG_VERSION"));
    credential_store::refuse_an_unknown_name()?;
    Ok(config)
}

/// Log filter, most specific source first: `RUST_LOG`, then `[core]
/// log_level`. Without either there is no log: what a person has to know is a
/// `# ...` line or the error.
fn log_filter(config: &Config, rust_log: Option<&str>) -> String {
    match (rust_log, &config.core.log_level) {
        (Some(filter), _) => filter.to_string(),
        (None, Some(level)) => format!("kurama={level}"),
        (None, None) => "off".to_string(),
    }
}

fn init_tracing(config: &Config) {
    let rust_log = std::env::var("RUST_LOG").ok();
    let (filter, ignored) = LogFilter::parse(&log_filter(config, rust_log.as_deref()));
    for directive in ignored {
        crate::console::progress!(
            "# ignoring the log directive `{directive}`: write it as target=level, the level one \
             of off, error, warn, info, debug, trace"
        );
    }

    // Logs go to stderr (held while the TUI owns the terminal, see
    // `crate::console`) so stdout stays reserved for the export script / JSON.
    // `KURAMA_LOG_FORMAT=json` prints one JSON object per line with the
    // module path in `target`, so a log line points at the source module
    // without further searching.
    let format = if std::env::var("KURAMA_LOG_FORMAT").as_deref() == Ok("json") {
        LogFormat::Json
    } else {
        // Piped stderr, dumb terminals and a run declared non-interactive
        // must not receive ANSI sequences, including logs emitted before the
        // TUI's terminal check.
        LogFormat::Plain {
            ansi: crate::shell::tui::terminal::rewrites_stderr_lines(),
        }
    };
    let writer = crate::console::LogWriter::new();
    tracing::subscriber::set_global_default(LogSubscriber::new(
        filter,
        format,
        move |line: &[u8]| writer.write(line),
    ))
    .expect("logging starts once per process");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::config::core::LogLevel;

    #[test]
    fn rust_log_wins_then_config_and_nothing_is_logged_unasked() {
        let mut config = Config::default();
        assert_eq!(log_filter(&config, None), "off");
        assert_eq!(log_filter(&config, Some("trace")), "trace");
        config.core.log_level = Some(LogLevel::Info);
        assert_eq!(log_filter(&config, None), "kurama=info");
        assert_eq!(log_filter(&config, Some("trace")), "trace");
    }
}
