//! `[aws]`: the session name template kurama gives AssumeRole and the proxy
//! its STS requests go through, both validated while the file is read, and
//! the MFA session cache.

use crate::domain::functions::{SessionNameConfig, validate_session_name_template};
use serde::{Deserialize, Serialize};

use super::default_true;

/// `[aws] sts_proxy`: the proxy every STS request kurama sends goes through
/// (GetSessionToken, and AssumeRole whichever keys sign it), and nothing
/// else. It holds no user name or password, so no secret sits in
/// config.toml.
///
/// ```toml
/// [aws]
/// sts_proxy = "socks5h://proxy.example.com:1080"  # or "http://127.0.0.1:8118"
/// ```
///
/// `url` is the value reduced to `scheme://host:port`, as messages name the
/// proxy; `uri` is what the connector dials, read here so a value it could
/// not use is refused with its line instead of at the first request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StsProxy {
    /// `http://` or `https://`: an HTTP proxy at `uri`, which kurama asks to
    /// CONNECT to an `https://` endpoint.
    Http { url: String, uri: hyper::Uri },
    /// `socks5://` or `socks5h://`: a SOCKS5 proxy at `uri` (`http://`, the
    /// plain TCP connection it is reached by; port 1080 when the URL names
    /// none). `socks5h` (`remote_dns`) hands it the endpoint's host name;
    /// `socks5` the address kurama resolved.
    Socks5 {
        url: String,
        uri: hyper::Uri,
        remote_dns: bool,
    },
}

/// Why a value is not a proxy. Neither repeats the value, which could hold
/// a password.
const NOT_A_PROXY: &str = "[aws] sts_proxy must be an http://, https://, socks5:// or socks5h:// URL of a host and an optional port, such as \"socks5h://proxy.example.com:1080\"";
const HOLDS_A_SECRET: &str =
    "[aws] sts_proxy must not hold a user name or password; kurama sends no proxy credentials";

/// The port a SOCKS proxy listens on when its URL names none.
const SOCKS_PORT: u16 = 1080;

impl StsProxy {
    /// The proxy `value` names: an `http://`, `https://`, `socks5://` or
    /// `socks5h://` URL of a host and an optional port -- no user name or
    /// password, path, query or fragment -- whose address the connector can
    /// dial.
    pub fn parse(value: &str) -> Result<Self, &'static str> {
        let url = url::Url::parse(value).map_err(|_| NOT_A_PROXY)?;
        if !url.username().is_empty() || url.password().is_some() {
            return Err(HOLDS_A_SECRET);
        }
        let remote_dns = match url.scheme() {
            "http" | "https" => None,
            "socks5" => Some(false),
            "socks5h" => Some(true),
            _ => return Err(NOT_A_PROXY),
        };
        // Anything after the port would be printed in every message and
        // used by nothing.
        if !matches!(url.path(), "" | "/") || url.query().is_some() || url.fragment().is_some() {
            return Err(NOT_A_PROXY);
        }
        // A SOCKS URL leaves the host opaque. Apply the same percent decoding
        // and IDNA rules as HTTP before naming or dialing the proxy.
        let host = url::Host::parse(url.host_str().ok_or(NOT_A_PROXY)?).map_err(|_| NOT_A_PROXY)?;
        // A SOCKS scheme has no default port, so a written one is kept.
        let address = format!(
            "{host}:{}",
            url.port_or_known_default().unwrap_or(SOCKS_PORT)
        );
        let named = format!("{}://{address}", url.scheme());
        let dial = |uri: &str| uri.parse::<hyper::Uri>().map_err(|_| NOT_A_PROXY);
        Ok(match remote_dns {
            None => Self::Http {
                uri: dial(&named)?,
                url: named,
            },
            Some(remote_dns) => Self::Socks5 {
                uri: dial(&format!("http://{address}"))?,
                url: named,
                remote_dns,
            },
        })
    }

    /// The URL, as kurama names the proxy in a message.
    pub fn url(&self) -> &str {
        match self {
            Self::Http { url, .. } | Self::Socks5 { url, .. } => url,
        }
    }
}

impl Serialize for StsProxy {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.url())
    }
}

impl<'de> Deserialize<'de> for StsProxy {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Self::parse(&value).map_err(serde::de::Error::custom)
    }
}

/// AWS settings.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct AwsConfig {
    /// Validated while the file is read: an unknown placeholder in the
    /// template is a `CONFIG_INVALID` error, and no later step re-validates.
    #[serde(
        default,
        deserialize_with = "deserialize_session_name",
        serialize_with = "serialize_session_name"
    )]
    pub session_name: SessionNameConfig,
    #[serde(default)]
    pub session_cache: SessionCacheConfig,
    /// The proxy kurama's STS requests go through; `None` sends them
    /// directly.
    #[serde(default)]
    pub sts_proxy: Option<StsProxy>,
}

fn deserialize_session_name<'de, D>(
    deserializer: D,
) -> std::result::Result<SessionNameConfig, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let toml = SessionNameToml::deserialize(deserializer)?;
    validate_session_name_template(&toml.template).map_err(|reason| {
        serde::de::Error::custom(format!(
            "Invalid [aws.session_name] template '{}': {reason}",
            toml.template
        ))
    })?;
    Ok(SessionNameConfig::new()
        .with_template(toml.template)
        .with_prefix(toml.prefix)
        .with_readonly_indicator(toml.readonly_indicator))
}

fn serialize_session_name<S>(
    config: &SessionNameConfig,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    SessionNameToml {
        template: config.template.clone(),
        prefix: config.prefix.clone(),
        readonly_indicator: config.readonly_indicator.clone(),
    }
    .serialize(serializer)
}

/// The TOML shape of `[aws.session_name]`; it becomes a `SessionNameConfig`
/// while the file is read.
///
/// # Example config.toml
/// ```toml
/// [aws.session_name]
/// template = "{prefix}-{readonly}-{profile}"  # default
/// prefix = "kurama"                           # default
/// readonly_indicator = "ro"                   # default
/// ```
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionNameToml {
    /// Template with {prefix}, {profile}, {readonly}, {role}, {account}
    /// placeholders
    #[serde(default = "default_session_name_template")]
    pub template: String,
    /// Value for the {prefix} placeholder
    #[serde(default = "default_session_name_prefix")]
    pub prefix: String,
    /// Value for the {readonly} placeholder in readonly mode
    #[serde(default = "default_session_name_readonly_indicator")]
    pub readonly_indicator: String,
}

impl Default for SessionNameToml {
    fn default() -> Self {
        let domain = SessionNameConfig::new();
        Self {
            template: domain.template,
            prefix: domain.prefix,
            readonly_indicator: domain.readonly_indicator,
        }
    }
}

fn default_session_name_template() -> String {
    SessionNameConfig::new().template
}

fn default_session_name_prefix() -> String {
    SessionNameConfig::new().prefix
}

fn default_session_name_readonly_indicator() -> String {
    SessionNameConfig::new().readonly_indicator
}

/// Settings for MFA-authenticated IAM-user sessions (independent of role duration).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionCacheConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_session_cache_duration")]
    pub duration: u64,
}

const fn default_session_cache_duration() -> u64 {
    43200
}

impl Default for SessionCacheConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            duration: default_session_cache_duration(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::config::Config;

    /// What `parse` made of a value: the URL kurama names, the URI the
    /// connector dials, and for SOCKS whether the proxy resolves the name.
    fn read(value: &str) -> (String, String, Option<bool>) {
        match StsProxy::parse(value).unwrap() {
            StsProxy::Http { url, uri } => (url, uri.to_string(), None),
            StsProxy::Socks5 {
                url,
                uri,
                remote_dns,
            } => (url, uri.to_string(), Some(remote_dns)),
        }
    }

    /// The URL is reduced to its scheme, host and port, the port written
    /// out: the default of an http(s) one, 1080 for a SOCKS one without.
    /// A SOCKS proxy is dialled over plain TCP, which the `http` URI says.
    #[rstest::rstest]
    #[case(
        "http://127.0.0.1:8118",
        "http://127.0.0.1:8118",
        "http://127.0.0.1:8118/",
        None
    )]
    #[case(
        "https://proxy.example.com",
        "https://proxy.example.com:443",
        "https://proxy.example.com:443/",
        None
    )]
    #[case(
        "HTTP://Proxy.Example.com:8080/",
        "http://proxy.example.com:8080",
        "http://proxy.example.com:8080/",
        None
    )]
    #[case(
        "socks5h://proxy.example.com:1080",
        "socks5h://proxy.example.com:1080",
        "http://proxy.example.com:1080/",
        Some(true)
    )]
    #[case(
        "socks5h://пример.рф:1080",
        "socks5h://xn--e1afmkfd.xn--p1ai:1080",
        "http://xn--e1afmkfd.xn--p1ai:1080/",
        Some(true)
    )]
    #[case(
        "socks5://prox%79.example.com",
        "socks5://proxy.example.com:1080",
        "http://proxy.example.com:1080/",
        Some(false)
    )]
    #[case(
        "socks5h://proxy.example.com:80",
        "socks5h://proxy.example.com:80",
        "http://proxy.example.com:80/",
        Some(true)
    )]
    #[case(
        "socks5://10.0.0.1",
        "socks5://10.0.0.1:1080",
        "http://10.0.0.1:1080/",
        Some(false)
    )]
    #[case(
        "SOCKS5H://[::1]:1081",
        "socks5h://[::1]:1081",
        "http://[::1]:1081/",
        Some(true)
    )]
    fn an_http_or_socks5_url_with_a_host_is_a_proxy(
        #[case] value: &str,
        #[case] url: &str,
        #[case] uri: &str,
        #[case] remote_dns: Option<bool>,
    ) {
        assert_eq!(read(value), (url.to_owned(), uri.to_owned(), remote_dns));
    }

    /// Among them a host the connector could not dial (a placeholder never
    /// filled in), and a path, query or fragment, which would be printed in
    /// every message and used by nothing -- `http://http://user:pass@host`
    /// is host `http` with the credentials in its path.
    #[rstest::rstest]
    #[case("")]
    #[case("127.0.0.1:8118")]
    #[case("proxy.example.com")]
    #[case("socks4://proxy.example.com:1080")]
    #[case("ftp://proxy.example.com")]
    #[case("http://")]
    #[case("socks5h://:1080")]
    #[case("socks5h://{host}:1080")]
    #[case("socks5h://user%40proxy.example.com")]
    #[case("socks5://proxy.example.com%2Fpath")]
    #[case("http://${PROXY}:8080")]
    #[case("http://proxy.example.com:8080/path")]
    #[case("http://proxy.example.com:8080/?query")]
    #[case("http://proxy.example.com:8080/#fragment")]
    #[case("socks5h://proxy.example.com:1080/path")]
    #[case("http://http://user:pass@proxy.example.com:8080")]
    fn anything_else_names_the_schemes_kurama_takes(#[case] value: &str) {
        let error = StsProxy::parse(value).expect_err("accepted");
        assert!(
            error.contains("http://, https://, socks5:// or socks5h://"),
            "{error}"
        );
    }

    /// A user name or password would be a secret in config.toml, and the
    /// refusal does not repeat it.
    #[rstest::rstest]
    #[case("http://user:hunter2@127.0.0.1:8118")]
    #[case("socks5h://user:hunter2@proxy.example.com:1080")]
    #[case("http://hunter2@127.0.0.1:8118")]
    #[case("socks5h://:hunter2@proxy.example.com:1080")]
    fn a_user_name_or_password_is_refused_without_repeating_it(#[case] value: &str) {
        let error = StsProxy::parse(value).expect_err("accepted");
        assert!(error.contains("user name or password"), "{error}");
        assert!(!error.contains("hunter2"), "{error}");
    }

    #[test]
    fn an_invalid_value_is_a_configuration_error_on_its_line_without_the_value() {
        let error =
            Config::parse("[aws]\nsts_proxy = \"socks5h://user:hunter2@proxy.example.com:1080\"\n")
                .expect_err("accepted");
        let message = format!("{error:#}");
        assert!(message.contains("config.toml line 2"), "{message}");
        assert!(message.contains("[aws] sts_proxy"), "{message}");
        assert!(!message.contains("hunter2"), "{message}");
    }

    #[test]
    fn the_key_is_read_and_absent_by_default() {
        assert_eq!(Config::parse("").unwrap().aws.sts_proxy, None);
        let config =
            Config::parse("[aws]\nsts_proxy = \"socks5h://proxy.example.com:1080\"\n").unwrap();
        assert_eq!(
            config.aws.sts_proxy.as_ref().map(StsProxy::url),
            Some("socks5h://proxy.example.com:1080")
        );
    }
}
