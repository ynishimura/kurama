//! The one way kurama saves config.toml: read it, build a candidate, validate the candidate whole, and replace the file atomically unless it changed since it was read.
//!
//! Every command that writes the file goes through [`ConfigFile`]:
//!
//! 1. [`ConfigFile::open`] reads the file `KURAMA_CONFIG_PATH` or the default
//!    location names; an absent file reads as empty and is created on save.
//! 2. The caller builds the whole new text -- [`ConfigFile::append`] for new
//!    units, keeping every byte already there, or [`ConfigFile::edit`] for
//!    an [`Edit`] of the file's document that changes only what it names.
//!    What a person gave passes [`check_input`](super::input::check_input)
//!    first.
//! 3. [`ConfigFile::validate`] (an append) or [`ConfigFile::validate_edit`]
//!    (an edit) reads the candidate as `Config::parse` does, then checks it
//!    against `~/.aws/config`, which the parse cannot see. A problem in what
//!    the input adds or changes is an [`InputError`]; one in the rest of the
//!    file is a configuration error.
//! 4. [`LockedConfig::write`] takes only a [`Validated`] candidate, so nothing
//!    unchecked is written, and replaces the file as an [`EditedFile`] does.
//!    A command saves with `save_config` (`src/shell/approval.rs`), which asks
//!    the person where an agent changes its own rules.
//!
//! Nothing here resolves a secret or reaches the network; the AWS config is
//! only read.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::Result;

use super::agent::changed_rules;
use super::diff::line_diff;
use super::edit::Edit;
use super::input::{InputError, check_input};
use super::references::{aws_references, check_aws};
use super::saved::{Saved, take_text};
use super::{Config, describe, line_of, read_error};
use crate::adapters::edited_file::{EditedFile, LockedFile, WriteError, separator};
use crate::adapters::error::CoreError;

/// config.toml as it was read before an edit.
#[derive(Debug)]
pub struct ConfigFile(EditedFile);

/// `fragment` put after the file.
#[derive(Debug)]
pub struct Appended {
    /// The file followed by `added`.
    candidate: String,
    /// Where the fragment starts in `candidate`.
    input_start: usize,
    /// What follows the original bytes: a separator, then the fragment.
    pub added: String,
    /// The units the fragment adds, in its order (`auth.github`).
    pub units: Vec<String>,
}

/// The file, which no other kurama process writes while this is there.
pub struct LockedConfig<'a>(LockedFile<'a>);

/// A candidate [`ConfigFile::validate`] or [`ConfigFile::validate_edit`]
/// passed; only this is saved.
#[derive(Debug)]
pub struct Validated {
    text: String,
    /// What could not be checked (the AWS profiles without an AWS config).
    pub warnings: Vec<String>,
}

impl Validated {
    /// The configuration the file will hold.
    pub fn config(&self) -> Result<Config> {
        Config::parse(&self.text)
    }
}

impl ConfigFile {
    /// The file `KURAMA_CONFIG_PATH`, else the default location, names.
    pub fn open() -> Result<Self> {
        Self::read(Config::config_path()?)
    }

    /// The file at `path`; an absent one is empty.
    pub fn read(path: PathBuf) -> Result<Self> {
        Ok(Self(EditedFile::read(path)?))
    }

    pub fn path(&self) -> &Path {
        self.0.path()
    }

    /// The text read; empty when there was no file.
    pub fn content(&self) -> &str {
        self.0.content()
    }

    /// The file with `fragment` after it: TOML that passes
    /// [`check_input`] and adds only units the file does not have. The
    /// file's bytes stay as they are; a newline and a blank line go before
    /// the fragment when the file does not end with them.
    pub fn append(&self, fragment: &str) -> Result<Appended> {
        self.append_to(self.content(), fragment)
    }

    /// [`Self::append`] after `content`: the file, or an edit of it.
    pub fn append_to(&self, content: &str, fragment: &str) -> Result<Appended> {
        let saved = Saved::parse(content).map_err(CoreError::from)?;
        let units = check_input(fragment)?.sections();
        let taken: Vec<String> = units
            .iter()
            .filter(|unit| saved.get(unit).is_some())
            .cloned()
            .collect();
        if !taken.is_empty() {
            return Err(InputError::Taken {
                path: self.path().to_owned(),
                units: taken,
            }
            .into());
        }
        let mut added = separator(content).to_owned();
        let input_start = content.len() + added.len();
        added.push_str(fragment);
        if !fragment.ends_with('\n') {
            added.push('\n');
        }
        Ok(Appended {
            candidate: format!("{content}{added}"),
            input_start,
            added,
            units,
        })
    }

    /// `appended` read as `Config::parse` reads it, then checked as
    /// [`Self::check`] says. A value `Config` refuses inside the fragment is
    /// named by its line in the fragment.
    pub async fn validate(&self, appended: &Appended) -> Result<Validated> {
        let text = &appended.candidate;
        let start = appended.input_start;
        let config: Config = toml::from_str(text).map_err(|error| match error.span() {
            Some(span) if span.start >= start => {
                let line = line_of(&text[start..], Some(span.start - start..span.end - start));
                anyhow::Error::from(InputError::Invalid(format!(
                    "the input line {}: {}",
                    line.unwrap_or(1),
                    describe(&error)
                )))
            }
            _ => read_error(text, &error).into(),
        })?;
        let before = messages_of(&toml::from_str(self.content())).await?;
        self.check(text.clone(), config, &appended.units, before)
            .await
    }

    /// The file's document, to edit in place. A file that is not TOML is not
    /// edited: its syntax error is the file's own `CONFIG_INVALID`.
    pub fn edit(&self) -> Result<Edit> {
        Ok(Edit::new(self.path(), self.content()).map_err(CoreError::from)?)
    }

    /// The edited document read as `Config::parse` reads it, then checked
    /// as [`Self::check`] says. What the edit brought in is the edit's
    /// mistake: a value `Config` refuses, named by its line in the edited
    /// file, unless the file read before the edit was refused for the same
    /// text on the same line; and a problem the file did not have
    /// before, wherever it is (an `[api.*]` header the new `header` of its
    /// auth forbids).
    pub async fn validate_edit(&self, edit: &Edit) -> Result<Validated> {
        let text = edit.text();
        let before = toml::from_str::<Config>(self.content());
        let config: Config = toml::from_str(&text).map_err(|error| {
            let line = line_of(&text, error.span());
            let refused = |text: &str, error: &toml::de::Error| {
                (
                    error.message().to_owned(),
                    line_of(text, error.span()),
                    error.span().map(|span| text[span].to_owned()),
                )
            };
            match &before {
                Err(own) if refused(self.content(), own) == refused(&text, &error) => {
                    anyhow::Error::from(read_error(self.content(), own))
                }
                _ => InputError::Invalid(format!(
                    "after the edit, config.toml line {}: {}",
                    line.unwrap_or(1),
                    describe(&error)
                ))
                .into(),
            }
        })?;
        let before = messages_of(&before).await?;
        self.check(text, config, &edit.units(), before).await
    }

    /// `config` checked as `Config::parse` checks it, then against the AWS
    /// config (see [`problems`]). A problem inside one of `units` -- what
    /// the input adds or changes -- or one not among those the file `had`
    /// before is an [`InputError`] and is reported first; any other is the
    /// file's own `CONFIG_INVALID`.
    async fn check(
        &self,
        text: String,
        config: Config,
        units: &[String],
        had: Option<Vec<String>>,
    ) -> Result<Validated> {
        let (found, warnings) = problems(&config).await?;
        let caused = |section: &str, error: &CoreError| {
            units
                .iter()
                .any(|unit| section == unit || section.starts_with(&format!("{unit}.")))
                || had
                    .as_ref()
                    .is_some_and(|had| !had.contains(&error.to_string()))
        };
        let first_caused = found
            .iter()
            .position(|(section, error)| caused(section, error));
        let mut found = found;
        if let Some(index) = first_caused {
            return Err(InputError::Section(found.swap_remove(index).1).into());
        }
        if let Some((_, error)) = found.into_iter().next() {
            return Err(error.into());
        }
        Ok(Validated { text, warnings })
    }

    /// The configuration in the file, unless it is one that kurama refuses.
    pub fn config(&self) -> Option<Config> {
        toml::from_str(self.content()).ok()
    }

    /// The sections where `validated` changes what an agent's run may do without
    /// a person.
    pub fn changed_rules(&self, validated: &Validated) -> Result<Vec<String>> {
        if let Some(before) = self.config() {
            return Ok(changed_rules(&before, &validated.config()?));
        }
        // What it allowed is not known, so any change counts.
        let parse = |text| Saved::parse(text).map_err(CoreError::from);
        let (before, after) = (parse(self.content())?, parse(&validated.text)?);
        let units: BTreeSet<String> = [before.units(), after.units()]
            .concat()
            .into_iter()
            .collect();
        let changes = |unit: &String| before.text_of(unit) != after.text_of(unit);
        Ok(units.into_iter().filter(changes).collect())
    }

    /// The lines of `sections` that `validated` changes, with literal secrets
    /// redacted and without a comment. The rules are first and an array is one
    /// line, as a person is shown so many lines only.
    pub fn changed_lines(&self, validated: &Validated, sections: &[String]) -> Result<Vec<String>> {
        let rules = sections.iter().filter(|name| name.starts_with("api."));
        let rules: Vec<String> = rules.map(|name| format!("{name}.agent")).collect();
        let text_of = |text: &str| -> Result<String> {
            let mut saved = Saved::parse(text).map_err(CoreError::from)?;
            saved.redact();
            let mut document = toml::from_str(&saved.text())?;
            let agent = sections.iter().filter(|name| *name == "agent");
            let rest = sections.iter().filter(|name| *name != "agent");
            let texts = agent.chain(&rules).chain(rest);
            Ok(texts
                .filter_map(|name| take_text(&mut document, name))
                .collect())
        };
        let mut lines = line_diff(&text_of(self.content())?, &text_of(&validated.text)?);
        lines.retain(|line| line.starts_with(['-', '+']) && line.len() > 1);
        Ok(lines)
    }

    /// The right to write the file, unless it is no longer what was read.
    pub fn lock(&self) -> Result<LockedConfig<'_>, WriteError> {
        Ok(LockedConfig(self.0.lock()?))
    }
}

impl LockedConfig<'_> {
    pub fn write(self, validated: Validated) -> Result<(), WriteError> {
        self.0.write(&validated.text)
    }
}

/// Every problem of `config`, in the order `kurama config check` finds
/// them: the rules `Config::parse` applies, then an `[auth.*]` named like an
/// AWS profile and a key that names none; and the warnings. Without an AWS
/// config the second check is a warning, as in `kurama config check`.
async fn problems(config: &Config) -> Result<(Vec<(String, CoreError)>, Vec<String>)> {
    let mut found = config.problems();
    let aws = check_aws(config).await?;
    found.extend(aws.collisions);
    let mut warnings = Vec::new();
    match aws.unknown {
        Some(unknown) => found.extend(unknown.into_iter().map(|reference| {
            let error = CoreError::config(format!(
                "{} names the AWS profile \"{}\", which is not in {}",
                reference.place(),
                reference.profile,
                aws.aws_config.display()
            ));
            (reference.section, error)
        })),
        None if !aws_references(config).is_empty() => warnings.push(format!(
            "{} does not exist: the AWS profiles that config.toml names are not checked",
            aws.aws_config.display()
        )),
        None => {}
    }
    Ok((found, warnings))
}

/// What is wrong with the file as it is; `None` when it is no configuration.
async fn messages_of(file: &Result<Config, toml::de::Error>) -> Result<Option<Vec<String>>> {
    let Ok(config) = file else { return Ok(None) };
    let (found, _) = problems(config).await?;
    let messages = found.into_iter().map(|(_, error)| error.to_string());
    Ok(Some(messages.collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXISTING: &str = "# mine\n[core]\nlog_level = \"debug\"   # keep this";
    const FRAGMENT: &str = "[auth.svc]\nkind = \"token\"\ntoken = \"op://Agent/svc/credential\"\n\n\
         [api.svc]\nbase_url = \"https://svc.example.com\"\nauth = \"svc\"\n";

    fn file_with(dir: &Path, content: Option<&str>) -> PathBuf {
        let path = dir.join("config.toml");
        if let Some(content) = content {
            std::fs::write(&path, content).unwrap();
        }
        path
    }

    #[test]
    fn an_append_keeps_the_original_bytes_and_separates_the_fragment() {
        let dir = tempfile::tempdir().unwrap();
        let file = ConfigFile::read(file_with(dir.path(), Some(EXISTING))).unwrap();
        let appended = file.append(FRAGMENT).unwrap();
        assert!(appended.candidate.starts_with(EXISTING));
        assert_eq!(appended.added, format!("\n\n{FRAGMENT}"));
        assert_eq!(appended.units, ["auth.svc", "api.svc"]);
        assert!(Config::parse(&appended.candidate).is_ok());

        let ended = ConfigFile::read(file_with(dir.path(), Some("[core]\n\n"))).unwrap();
        assert_eq!(ended.append("[aws]").unwrap().added, "[aws]\n");
        let absent = ConfigFile::read(dir.path().join("none.toml")).unwrap();
        assert_eq!(absent.append(FRAGMENT).unwrap().candidate, FRAGMENT);
    }

    #[test]
    fn a_unit_the_file_has_is_refused_whole() {
        let dir = tempfile::tempdir().unwrap();
        let file = ConfigFile::read(file_with(
            dir.path(),
            Some("[api.svc]\nbase_url = \"https://old\"\n[aws.session_name]\nprefix = \"x\"\n"),
        ))
        .unwrap();
        let taken = |fragment| match file.append(fragment).unwrap_err().downcast::<InputError>() {
            Ok(InputError::Taken { units, .. }) => units,
            other => panic!("{other:?}"),
        };
        assert_eq!(taken(FRAGMENT), ["api.svc"]);
        assert_eq!(taken("[aws.session_name]\n"), ["aws.session_name"]);
        assert_eq!(taken("[aws]\n"), ["aws"]);
        // A table the file does not have, below one it has.
        let added = file.append("[aws.session_cache]\nduration = 3600\n");
        assert_eq!(added.unwrap().units, ["aws.session_cache"]);
    }

    #[test]
    fn an_input_the_policy_refuses_is_not_appended() {
        let dir = tempfile::tempdir().unwrap();
        let file = ConfigFile::read(file_with(dir.path(), Some(EXISTING))).unwrap();
        let error = file.append("auth.n.kind = \"token\"\n").unwrap_err();
        assert!(matches!(
            error.downcast_ref::<InputError>(),
            Some(InputError::KeyOutsideTable)
        ));
    }

    /// What the input makes wrong is the input's mistake, also in a table that
    /// the file has and the input adds one below; what was wrong before is not.
    #[tokio::test]
    async fn a_problem_is_the_inputs_when_the_file_did_not_have_it() {
        let dir = tempfile::tempdir().unwrap();
        let blames_the_input = async |content: &str, fragment: &str| {
            let file = ConfigFile::read(file_with(dir.path(), Some(content))).unwrap();
            let appended = file.append(fragment).unwrap();
            let error = file.validate(&appended).await.unwrap_err();
            matches!(error.downcast_ref(), Some(InputError::Section(_)))
        };
        // A client, where the file has the one token of all.
        let shared = "[mcp]\ntoken = \"op://Agent/mcp/token\"\n";
        let client = "[mcp.clients.reader]\ntoken = \"op://Agent/reader/token\"\ntools = []\n";
        assert!(blames_the_input(shared, client).await);
        assert!(!blames_the_input("[mcp]\ntools = [\"none\"]\n", "[core]\n").await);
    }

    /// A value the edit wrote wrong is the edit's mistake, named by its line
    /// in the edited file; a file that was refused before the edit keeps its
    /// own error, with its own line.
    #[tokio::test]
    async fn a_type_error_is_the_edits_or_the_files_own() {
        let dir = tempfile::tempdir().unwrap();
        let file = ConfigFile::read(file_with(dir.path(), Some(EXISTING))).unwrap();
        let mut edit = file.edit().unwrap();
        edit.set("core.log_level", "42").unwrap();
        let error = file.validate_edit(&edit).await.unwrap_err();
        match error.downcast_ref::<InputError>() {
            Some(InputError::Invalid(message)) => {
                assert!(
                    message.starts_with("after the edit, config.toml line 3:"),
                    "{message}"
                )
            }
            other => panic!("{other:?}"),
        }

        let broken = "[core]\nlog_level = 1\n\n[api.x]\nbase_url = \"https://x\"\n";
        let file = ConfigFile::read(file_with(dir.path(), Some(broken))).unwrap();
        let mut edit = file.edit().unwrap();
        edit.set("api.x.base_url", "\"https://y\"").unwrap();
        let error = file.validate_edit(&edit).await.unwrap_err();
        assert!(error.downcast_ref::<InputError>().is_none(), "{error:#}");
        assert!(
            error.to_string().contains("config.toml line 2:"),
            "{error:#}"
        );
        // One literal in place of another is refused in the same words.
        let literal = "[auth.x]\nkind = \"token\"\ntoken = \"old\"\n";
        let file = ConfigFile::read(file_with(dir.path(), Some(literal))).unwrap();
        let mut edit = file.edit().unwrap();
        edit.set("auth.x.token", "\"new\"").unwrap();
        let error = file.validate_edit(&edit).await.unwrap_err();
        assert!(error.downcast_ref::<InputError>().is_some(), "{error:#}");
        // An edit that fixes the file's error and makes another is named
        // by the new error, not the old one.
        let file =
            ConfigFile::read(file_with(dir.path(), Some("[core]\nlog_level = 1\n"))).unwrap();
        let mut edit = file.edit().unwrap();
        edit.replace("[core]\nlog_level = \"debug\"\nbogus = 1\n")
            .unwrap();
        let error = file.validate_edit(&edit).await.unwrap_err();
        match error.downcast_ref::<InputError>() {
            Some(InputError::Invalid(message)) => assert!(
                message.starts_with("after the edit, config.toml line 3:")
                    && message.contains("bogus"),
                "{message}"
            ),
            other => panic!("{other:?}: {error:#}"),
        }
        let syntax = ConfigFile::read(file_with(dir.path(), Some("[core\n"))).unwrap();
        assert!(syntax.edit().is_err());
    }
}
