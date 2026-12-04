//! Where the cases are: `tests/cases/<feature>/<id>.toml`, one level down,
//! as the feature map, `impact`, `scenarios-check` and the matrix read them.
//! `tests/cases.rs` finds the same files when it runs, one test each (#85).

use std::path::Path;

/// Every case file, `tests/cases/<feature>/<id>.toml` relative to `root`, in
/// path order. Only the feature directories hold cases, one level deep.
pub(crate) fn case_files(root: &Path) -> Result<Vec<String>, String> {
    let mut files = Vec::new();
    let features = std::fs::read_dir(root.join("tests/cases"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir());
    for dir in features {
        for entry in std::fs::read_dir(&dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .flatten()
        {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "toml")
                && let Ok(relative) = path.strip_prefix(root)
            {
                files.push(relative.display().to_string());
            }
        }
    }
    files.sort_by(|a, b| Path::new(a).cmp(Path::new(b)));
    Ok(files)
}

/// The feature and the file name of a case file, from its path relative to
/// the repository. A case is `tests/cases/<feature>/<id>.toml`; a `.toml`
/// directly under `tests/cases/` is a declaration the matrix reads, not a
/// case.
pub(crate) fn case_path(file: &str) -> Option<(&str, &str)> {
    let (feature, rest) = file.strip_prefix("tests/cases/")?.split_once('/')?;
    let id = rest.strip_suffix(".toml")?;
    (!id.contains('/')).then_some((feature, id))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A case file is claimed by the feature its directory is named after;
    /// a file elsewhere under tests/cases/, or not a case, is claimed by
    /// nobody this way.
    #[test]
    fn a_case_file_belongs_to_the_feature_of_its_directory() {
        let feature = |file| case_path(file).map(|(feature, _)| feature);
        assert_eq!(
            feature("tests/cases/api-client/api_x.toml"),
            Some("api-client")
        );
        assert_eq!(feature("tests/cases/api-client/notes.md"), None);
        assert_eq!(feature("tests/cases/README.md"), None);
        assert_eq!(feature("tests/scenarios/api_client.rs"), None);
    }

    #[test]
    fn a_case_file_names_the_scenario_it_declares() {
        let case_name = |file| case_path(file).map(|(_, id)| id);
        assert_eq!(
            case_name("tests/cases/config/config_x_exits_2.toml"),
            Some("config_x_exits_2")
        );
        assert_eq!(case_name("tests/cases/config/README.md"), None);
        assert_eq!(case_name("tests/cases/not-applicable.toml"), None);
        assert_eq!(case_name("tests/cases/unclassified-baseline.toml"), None);
        assert_eq!(case_name("tests/scenarios/config.rs"), None);
    }
}
