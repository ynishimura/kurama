//! Process bootstrap for commands that need configuration: load `config.toml`
//! and initialize logging.
//!
//! `init` and `agent` skip this (see `CliCommand::needs_bootstrap`)
//! because they run at every shell startup.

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

/// Log filter, most specific source first: `RUST_LOG`, `[core] log_level`,
/// then `warn` on a terminal and `info` when piped.
fn log_filter(config: &Config, rust_log: Option<&str>, tty: bool) -> String {
    if let Some(filter) = rust_log {
        return filter.to_string();
    }
    if let Some(level) = &config.core.log_level {
        return format!("kurama={level}");
    }
    if tty {
        "kurama=warn".to_string()
    } else {
        "kurama=info".to_string()
    }
}

fn init_tracing(config: &Config) {
    let rust_log = std::env::var("RUST_LOG").ok();
    let (filter, ignored) = LogFilter::parse(&log_filter(
        config,
        rust_log.as_deref(),
        crate::shell::tui::terminal::stdout_is_interactive(),
    ));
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

    #[test]
    fn rust_log_wins_then_config_then_tty() {
        let mut config = Config::default();
        assert_eq!(log_filter(&config, Some("trace"), true), "trace");
        config.core.log_level = Some("error".to_string());
        assert_eq!(log_filter(&config, None, true), "kurama=error");
        config.core.log_level = None;
        assert_eq!(log_filter(&config, None, true), "kurama=warn");
        assert_eq!(log_filter(&config, None, false), "kurama=info");
    }
}
