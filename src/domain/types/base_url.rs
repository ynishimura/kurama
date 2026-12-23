//! Where the requests of an API go: the `base_url` of its `[api.*]` section, or for a description file opened by its path `--base-url` or the server the file names.

use super::api_spec::ApiSpec;
use super::oauth_client::check_http_url;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BaseUrl {
    /// `base_url` of the `[api.*]` section.
    Configured(String),
    /// `--base-url`, for a description file opened by its path.
    Given(String),
    /// The server the description file names, known once it is read.
    OfDescription,
}

impl BaseUrl {
    /// Whether an `[api.*]` section says it. A description file opened by
    /// its path has no section: no credential, no policy and no history.
    pub fn is_configured(&self) -> bool {
        matches!(self, Self::Configured(_))
    }

    /// The URL the paths of the API are under; `None` when neither the
    /// person nor the description says.
    pub fn resolve<'a>(&'a self, spec: Option<&'a ApiSpec>) -> Option<&'a str> {
        match self {
            Self::Configured(url) | Self::Given(url) => Some(url),
            Self::OfDescription => spec?.base_url.as_deref(),
        }
    }

    /// The `--base-url` a command that repeats a call has to pass.
    pub fn option(&self) -> Option<&str> {
        match self {
            Self::Given(url) => Some(url),
            Self::Configured(_) | Self::OfDescription => None,
        }
    }
}

impl std::fmt::Display for BaseUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Configured(url) | Self::Given(url) => url,
            Self::OfDescription => "the server the description names",
        })
    }
}

/// `value` is a URL requests may go to without a section saying so: http(s),
/// no user name or password, which would be sent as a credential, and
/// nothing a path cannot follow.
pub fn check_base_url(key: &str, value: &str) -> Result<(), String> {
    check_http_url(key, value)?;
    let url = url::Url::parse(value).expect("check_http_url parsed it");
    if !url.username().is_empty() || url.password().is_some() {
        return Err(format!("{key} must hold no user name or password"));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(format!("{key} must hold no query or fragment"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_base_url_is_http_and_carries_no_credential() {
        for url in [
            "https://x.example/v1",
            "http://10.0.0.1:8080",
            "http://localhost",
        ] {
            assert_eq!(check_base_url("--base-url", url), Ok(()), "{url}");
        }
        for (url, reason) in [
            ("/api/v3", "--base-url is not a URL"),
            ("ftp://x.example", "got scheme 'ftp'"),
            ("https://me@x.example", "no user name or password"),
            ("https://:pw@x.example", "no user name or password"),
            ("https://x.example/v1?t=1", "no query or fragment"),
            ("https://x.example/v1#pets", "no query or fragment"),
        ] {
            let error = check_base_url("--base-url", url).unwrap_err();
            assert!(error.contains(reason), "{url}: {error}");
            assert!(!error.contains("pw"), "{error}");
        }
    }
}
