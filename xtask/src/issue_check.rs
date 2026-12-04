//! `cargo xtask issue-check <FILE|-|ISSUE>`: the declarations of an issue
//! body, checked before the issue is posted.
//!
//! `conflicts` needs two posted issues, so a body used to be checked only
//! after it was on GitHub, and a note written on the `Affects:` line was
//! found after five issues had gone out with it. This reads a file or stdin
//! as well as a posted issue and asks what `conflicts` asks with the same
//! function: does the `Affects:` line resolve. Labels and `blocked_by` live
//! on GitHub, not in the body, and are not checked here.

use std::io::Read;

use crate::conflicts::declaration_from;
use crate::issue::issue_body;
use crate::load_features;

const USAGE: &str = "\
usage: cargo xtask issue-check <FILE|-|ISSUE>

  FILE    an issue body not posted yet; nothing is read from GitHub
  -       the same, from stdin
  ISSUE   a posted issue, read through gh

Checks the `Affects:` line against .agent/features/. Labels and blocked_by
are not in the body and are not checked.
";

#[derive(Debug, PartialEq)]
enum Source {
    File(String),
    Stdin,
    Issue(u64),
}

fn parse(args: &[String]) -> Result<Source, String> {
    match args {
        [arg] if arg == "--help" || arg == "-h" => Err(USAGE.to_string()),
        [arg] if arg == "-" => Ok(Source::Stdin),
        [arg] => Ok(match crate::issue::issue_number(arg, USAGE) {
            Ok(number) => Source::Issue(number),
            Err(_) => Source::File(arg.clone()),
        }),
        _ => Err(format!("one body at a time\n\n{USAGE}")),
    }
}

pub fn issue_check(args: &[String]) -> Result<(), String> {
    let source = parse(args)?;
    let (label, number, body) = match &source {
        Source::File(path) => (
            path.clone(),
            0,
            std::fs::read_to_string(path).map_err(|error| format!("{path}: {error}"))?,
        ),
        Source::Stdin => {
            let mut body = String::new();
            std::io::stdin()
                .read_to_string(&mut body)
                .map_err(|error| format!("stdin: {error}"))?;
            ("stdin".to_string(), 0, body)
        }
        Source::Issue(number) => (format!("#{number}"), *number, issue_body(*number)?),
    };
    let findings = check(number, &body, &load_features()?);
    print!("{label}\n{}", render(&findings));
    if findings.failed() {
        Err(format!("{label}: the body does not declare what it has to"))
    } else {
        Ok(())
    }
}

#[derive(Debug)]
struct Findings {
    /// The features and file count the `Affects:` line resolves to, or why
    /// it does not.
    affects: Result<(Vec<String>, usize), String>,
}

impl Findings {
    fn failed(&self) -> bool {
        self.affects.is_err()
    }
}

fn check(number: u64, body: &str, features: &crate::FeatureMap) -> Findings {
    // A body not posted yet has no number, and the messages say `issue #N`.
    let affects = declaration_from(number, body, features)
        .map(|declaration| (declaration.features.clone(), declaration.files.len()))
        .map_err(|error| match number {
            0 => error.replacen("issue #0", "the body", 1),
            _ => error,
        });
    Findings { affects }
}

fn render(findings: &Findings) -> String {
    let mut out = String::new();
    match &findings.affects {
        Ok((features, files)) => out.push_str(&format!(
            "  Affects:      ok  {} ({files} file(s))\n",
            features.join(", ")
        )),
        Err(error) => out.push_str(&format!("  Affects:      FAIL  {error}\n")),
    }
    out.push_str("  labels, blocked_by: not checked (they are not in the body)\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args;

    #[test]
    fn a_number_is_an_issue_a_dash_is_stdin_and_anything_else_a_file() {
        assert_eq!(parse(&args(&["91"])).unwrap(), Source::Issue(91));
        assert_eq!(parse(&args(&["#91"])).unwrap(), Source::Issue(91));
        assert_eq!(parse(&args(&["-"])).unwrap(), Source::Stdin);
        assert_eq!(
            parse(&args(&["draft.md"])).unwrap(),
            Source::File("draft.md".into())
        );
        assert!(parse(&[]).is_err());
        assert!(parse(&args(&["a.md", "b.md"])).is_err());
    }

    #[test]
    fn a_body_that_declares_what_it_has_to_passes() {
        let features = load_features().unwrap();
        let findings = check(0, "Affects: oauth, xtask/xtask/\n", &features);

        assert!(!findings.failed(), "{findings:?}");
        assert_eq!(findings.affects.as_ref().unwrap().0, ["oauth", "xtask"]);
        assert!(render(&findings).contains("Affects:      ok  oauth, xtask"));
    }

    /// #55: the note is reported as a line that cannot be read, not as an
    /// unknown feature.
    #[test]
    fn a_note_on_the_affects_line_fails_as_an_unreadable_line() {
        let features = load_features().unwrap();

        let findings = check(0, "Affects: oauth （メモ）\n", &features);

        assert!(findings.failed());
        let error = findings.affects.unwrap_err();
        assert!(error.contains("cannot be read"), "{error}");
        assert!(!error.contains("unknown feature"), "{error}");
        assert!(error.starts_with("the body:"), "{error}");
    }

    #[test]
    fn what_the_body_cannot_say_is_reported_as_not_checked() {
        let features = load_features().unwrap();

        let text = render(&check(0, "Affects: oauth\n", &features));

        assert!(text.contains("labels, blocked_by: not checked"), "{text}");
    }
}
