//! An issue on GitHub: the number a command is given, and the body
//! `conflicts`, `scenarios-check` and `issue-check` read through `gh`.

use std::process::Command;

/// An issue named on the command line, `42` or `#42`.
pub(crate) fn issue_number(arg: &str, usage: &str) -> Result<u64, String> {
    arg.strip_prefix('#')
        .unwrap_or(arg)
        .parse()
        .map_err(|_| format!("`{arg}` is not an issue number\n\n{usage}"))
}

/// The body of an issue, read through `gh`. The three commands read the same
/// bodies, and one reader is what keeps them failing alike when `gh` is
/// missing or the issue cannot be read.
pub(crate) fn issue_body(issue: u64) -> Result<String, String> {
    let output = Command::new("gh")
        .args(["issue", "view", &issue.to_string(), "--json", "body"])
        .current_dir(crate::root())
        .output()
        .map_err(|error| {
            format!("gh is not available ({error}); install the GitHub CLI and run `gh auth login`")
        })?;
    if !output.status.success() {
        return Err(format!(
            "gh issue view {issue} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let view: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("gh issue view {issue}: {error}"))?;
    Ok(view["body"].as_str().unwrap_or_default().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_issue_is_named_with_or_without_its_hash() {
        assert_eq!(issue_number("42", "usage"), Ok(42));
        assert_eq!(issue_number("#42", "usage"), Ok(42));
        let refused = issue_number("HEAD", "usage").unwrap_err();
        assert!(
            refused.starts_with("`HEAD` is not an issue number"),
            "{refused}"
        );
    }
}
