//! Open a URL in the person's browser: `/usr/bin/open` on macOS, whatever
//! `PATH` an agent set, as the URL can sign its holder in; `xdg-open`
//! elsewhere. A `test-fakes` build takes the `open` that scenarios put on `PATH`.

use std::process::{Command, ExitStatus, Stdio};

/// Why the URL opener did not open the URL.
#[derive(Debug, thiserror::Error)]
pub enum BrowserError {
    #[error("the link is no http(s) URL")]
    NotAWebPage,

    #[error("could not run `{program}`")]
    Spawn {
        program: &'static str,
        #[source]
        source: std::io::Error,
    },

    #[error("`{program}` exited with {status}")]
    Exited {
        program: &'static str,
        status: ExitStatus,
    },
}

/// Hand `url` to the opener and wait for it: the opener returns once the
/// browser has the URL, and its exit status is the only word on whether it
/// did. The opener starts programs and opens files too, and a link can come
/// from an API description, so it gets web pages only.
pub fn open_url(url: &str) -> Result<(), BrowserError> {
    if !is_web_page(url) {
        return Err(BrowserError::NotAWebPage);
    }
    let program = match (cfg!(target_os = "macos"), cfg!(feature = "test-fakes")) {
        (true, false) => "/usr/bin/open",
        (true, true) => "open",
        (false, _) => "xdg-open",
    };
    let status = Command::new(program)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|source| BrowserError::Spawn { program, source })?;
    if status.success() {
        Ok(())
    } else {
        Err(BrowserError::Exited { program, status })
    }
}

fn is_web_page(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_web_page_reaches_the_opener() {
        for url in ["https://docs.example/x", "http://127.0.0.1:8080/callback"] {
            assert!(is_web_page(url), "{url}");
        }
        for url in [
            "file:///Applications/Calculator.app",
            "/Applications/Calculator.app",
            "-aCalculator",
            "vscode://file/etc/hosts",
        ] {
            assert!(!is_web_page(url), "{url}");
        }
    }
}
