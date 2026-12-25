//! `[core]`: settings that do not depend on a provider.
//!
//! ```toml
//! [core]
//! log_level = "info" # off, error, warn, info, debug or trace
//! ```

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct CoreConfig {
    /// Log level for kurama's own events; `RUST_LOG` wins, and names any
    /// target.
    #[serde(default)]
    pub log_level: Option<LogLevel>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, strum::Display)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum LogLevel {
    Off,
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

#[cfg(test)]
mod tests {
    use super::super::Config;

    #[test]
    fn a_log_level_is_one_there_is() {
        let level = |written: &str| {
            Config::parse(&format!("[core]\nlog_level = \"{written}\"\n"))
                .map(|config| config.core.log_level.unwrap().to_string())
                .map_err(|error| error.to_string())
        };
        for name in ["off", "error", "warn", "info", "debug", "trace"] {
            assert_eq!(level(name).unwrap(), name);
        }
        for wrong in ["wranig", "", "hyper=trace"] {
            let message = level(wrong).unwrap_err();
            assert!(
                message.contains("config.toml line 2: ")
                    && message.contains("`off`, `error`, `warn`, `info`, `debug`, `trace`"),
                "{message}"
            );
        }
    }
}
