//! Reads ~/.aws/config and ~/.aws/credentials; `parser` makes profiles of what
//! they say.

use super::parser;
use crate::adapters::utils::path;
use crate::domain::Profile;
use anyhow::Result;
use std::collections::HashMap;
use std::io::{Error, ErrorKind};
use std::path::PathBuf;
use tracing::debug;

/// AWS configuration loader for ~/.aws/config and ~/.aws/credentials
///
/// This struct handles file I/O operations only.
/// Parsing logic is delegated to pure functions in the `parser` module.
///
/// Keys are taken by the AWS SDK or from 1Password, never from here: the
/// credentials file is read for the names it has.
pub struct AwsConfigLoader {
    aws_dir: PathBuf,
}

impl AwsConfigLoader {
    /// Create a new AWS config loader
    pub fn new() -> Result<Self> {
        let aws_dir = path::get_aws_config_dir()?;
        Ok(Self { aws_dir })
    }

    /// Create a loader with a custom AWS directory (for testing)
    #[cfg(test)]
    pub fn with_dir(aws_dir: PathBuf) -> Self {
        Self { aws_dir }
    }

    /// Load the AWS profiles of ~/.aws/config and ~/.aws/credentials together,
    /// and why the second cannot be read. A sandbox may withhold it: the
    /// profiles of the config file stay.
    pub fn load_profiles(&self) -> Result<(HashMap<String, Profile>, Option<Error>)> {
        let config = self.read_config_file()?.unwrap_or_default();
        let (credentials, unreadable) = match self.read_credentials_file() {
            Ok(credentials) => (credentials, None),
            Err(error) => (String::new(), Some(error)),
        };
        let profiles = parser::parse_aws_profiles(&config, &credentials);

        // Log results
        debug!("Loaded {} profiles", profiles.len());
        for (name, profile) in &profiles {
            debug!(
                "  Profile '{}': region={:?}, can_assume_role={}",
                name,
                profile.region_raw(),
                profile.can_assume_role()
            );
        }

        Ok((profiles, unreadable))
    }

    // =========================================================================
    // Private I/O Methods
    // =========================================================================

    /// Read the config file content
    ///
    /// Returns `Ok(None)` if file doesn't exist.
    fn read_config_file(&self) -> Result<Option<String>> {
        let config_path = self.resolve_config_path();

        if !config_path.exists() {
            debug!("AWS config file not found: {:?}", config_path);
            return Ok(None);
        }

        debug!("Reading AWS config file: {:?}", config_path);
        let content = std::fs::read_to_string(&config_path)?;
        debug!("Read {} bytes from config file", content.len());

        Ok(Some(content))
    }

    /// The shared credentials file the AWS SDK reads, empty when there is none.
    pub(super) fn read_credentials_file(&self) -> std::io::Result<String> {
        let path = self
            .path_of_env("AWS_SHARED_CREDENTIALS_FILE")
            .unwrap_or_else(|| self.aws_dir.join("credentials"));
        match std::fs::read_to_string(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(String::new()),
            read => read.map_err(|error| {
                Error::new(
                    error.kind(),
                    format!("{} cannot be read: {error}", path.display()),
                )
            }),
        }
    }

    /// Resolve the config file path
    ///
    /// Priority: AWS_CONFIG_FILE env var > default path
    pub(crate) fn resolve_config_path(&self) -> PathBuf {
        self.config_source().0
    }

    /// The config file and whether `AWS_CONFIG_FILE` named it.
    pub(crate) fn config_source(&self) -> (PathBuf, bool) {
        match self.path_of_env("AWS_CONFIG_FILE") {
            Some(path) => (path, true),
            None => (self.aws_dir.join("config"), false),
        }
    }

    /// The path in the variable `name`. Like the AWS tools it takes a `~` that
    /// the shell left alone for the home directory.
    fn path_of_env(&self, name: &str) -> Option<PathBuf> {
        let path = std::env::var(name).ok()?;
        Some(match path.strip_prefix("~/") {
            Some(rest) => self.aws_dir.with_file_name(rest),
            None => path.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::utils::test_env;

    // Note: Parser unit tests are in parser.rs
    // This module only tests I/O integration

    #[test]
    #[serial_test::serial]
    fn test_resolve_config_path_default() {
        let loader = AwsConfigLoader::with_dir(PathBuf::from("/home/user/.aws"));
        // Without AWS_CONFIG_FILE env var, uses default
        test_env::remove("AWS_CONFIG_FILE");
        let path = loader.resolve_config_path();
        assert_eq!(path, PathBuf::from("/home/user/.aws/config"));
        assert!(!loader.config_source().1);
    }

    #[test]
    #[serial_test::serial]
    fn the_credentials_file_is_the_one_the_sdk_reads() {
        let home = tempfile::tempdir().unwrap();
        let aws_dir = home.path().join(".aws");
        std::fs::create_dir(&aws_dir).unwrap();
        std::fs::write(aws_dir.join("credentials"), "[work]\n").unwrap();
        std::fs::write(aws_dir.join("alt"), "[alt]\n").unwrap();
        let loader = AwsConfigLoader::with_dir(aws_dir.clone());
        let previous = std::env::var_os("AWS_SHARED_CREDENTIALS_FILE");
        let read = |file: Option<&str>| {
            test_env::set_or_remove("AWS_SHARED_CREDENTIALS_FILE", file);
            loader.read_credentials_file().unwrap()
        };
        let results = [
            read(None),
            read(aws_dir.join("alt").to_str()),
            read(Some("~/.aws/alt")),
            read(Some("~/.aws/gone")),
        ];
        test_env::set_or_remove("AWS_SHARED_CREDENTIALS_FILE", previous);
        assert_eq!(results, ["[work]\n", "[alt]\n", "[alt]\n", ""]);
    }

    #[test]
    #[serial_test::serial]
    fn aws_config_file_names_the_file_and_says_so() {
        let loader = AwsConfigLoader::with_dir(PathBuf::from("/home/user/.aws"));
        let previous = std::env::var_os("AWS_CONFIG_FILE");
        let sources = ["/elsewhere/aws.ini", "~/.aws/work"].map(|file| {
            test_env::set("AWS_CONFIG_FILE", file);
            loader.config_source()
        });
        test_env::set_or_remove("AWS_CONFIG_FILE", previous.as_ref());
        // The shell leaves the `~` of a quoted value alone.
        let paths = ["/elsewhere/aws.ini", "/home/user/.aws/work"];
        assert_eq!(sources, paths.map(|path| (PathBuf::from(path), true)));
    }
}
