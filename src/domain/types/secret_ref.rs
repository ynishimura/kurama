//! Where a secret in configuration is read from: a `<scheme>://` reference or
//! the value itself, parsed once when the file is read.

/// The AWS service an `aws-*://` reference reads from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AwsSecretStore {
    /// Secrets Manager `GetSecretValue`; a JSON `SecretString` can be indexed
    /// with `#<key>`.
    SecretsManager,
    /// Parameter Store `GetParameter` with `WithDecryption=true`.
    ParameterStore,
}

impl AwsSecretStore {
    /// The scheme that names this store in a reference.
    pub const fn scheme(self) -> &'static str {
        match self {
            Self::SecretsManager => "aws-secrets",
            Self::ParameterStore => "aws-ssm",
        }
    }

    /// The API call that reads a secret from this store, as IAM names it.
    pub const fn read_action(self) -> &'static str {
        match self {
            Self::SecretsManager => "secretsmanager:GetSecretValue",
            Self::ParameterStore => "ssm:GetParameter",
        }
    }

    /// The error code with which this store says no such name exists. Both
    /// stores also answer it for a name the role may not see, so it names
    /// the name first without ruling out the permission.
    pub const fn not_found_code(self) -> &'static str {
        match self {
            Self::SecretsManager => "ResourceNotFoundException",
            Self::ParameterStore => "ParameterNotFound",
        }
    }

    /// What the role has to be allowed to do. A refusal names it, because the
    /// service says only that access was denied.
    pub fn iam_actions(self) -> &'static str {
        match self {
            Self::SecretsManager => {
                "secretsmanager:GetSecretValue, and kms:Decrypt when the secret uses a customer-managed key"
            }
            Self::ParameterStore => "ssm:GetParameter, and kms:Decrypt for a SecureString",
        }
    }
}

/// A secret AWS holds, as one reference string names it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AwsSecretRef {
    pub store: AwsSecretStore,
    /// The `~/.aws/config` profile whose role reads it, through the same
    /// AssumeRole path as `kurama env`.
    pub aws_profile: String,
    /// The secret name or ARN; a parameter name always starts with `/`.
    pub id: String,
    /// The region the reference names, from the ARN or from `?region=`. The
    /// AWS profile's region stands in when it names none.
    pub region: Option<String>,
    /// The top-level key of a JSON `SecretString`; the whole string when
    /// absent. Secrets Manager only.
    pub json_key: Option<String>,
}

impl AwsSecretRef {
    /// Where to read it, between what the reference says and what the AWS
    /// profile does. `None` is a reference nobody can resolve.
    pub fn region_in(&self, profile_region: Option<&str>) -> Option<String> {
        self.region
            .clone()
            .or_else(|| profile_region.map(str::to_owned))
    }

    /// The reference as it is written. A parameter name keeps the leading `/`
    /// internally and is written without it, so what a person wrote parses
    /// back to the same value.
    fn write(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let id = match self.store {
            AwsSecretStore::ParameterStore => self.id.trim_start_matches('/'),
            AwsSecretStore::SecretsManager => &self.id,
        };
        write!(f, "{}://{}/{id}", self.store.scheme(), self.aws_profile)?;
        // An ARN already says where it is, so writing `?region=` for it would
        // add an option the reference never carried.
        if let Some(region) = self
            .region
            .as_deref()
            .filter(|region| arn_region(&self.id) != Some(region))
        {
            write!(f, "?region={region}")?;
        }
        if let Some(key) = &self.json_key {
            write!(f, "#{key}")?;
        }
        Ok(())
    }
}

impl std::fmt::Display for AwsSecretRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.write(f)
    }
}

/// A secret: a reference resolved when it is needed, or the value itself.
#[derive(Clone, PartialEq, Eq)]
pub enum SecretRef {
    /// `op://<vault>/<item>/<field>`, read through the 1Password CLI.
    OnePassword(String),
    /// `aws-secrets://` or `aws-ssm://`, read with the role of an AWS profile.
    /// Boxed because this variant is five fields wide and a `SecretRef` sits
    /// inside every configured source, which the workflow carries by value.
    Aws(Box<AwsSecretRef>),
    /// `keychain://<name>`: the key a person pasted for `[auth.<name>]`, kept
    /// in the credential store of this machine.
    Keychain(String),
    Literal(String),
}

/// Reads what follows `<scheme>://`, given the whole value too.
type SchemeParser = fn(value: &str, rest: &str) -> Result<SecretRef, String>;

/// Every scheme a reference can name. `SecretRef::parse` dispatches through
/// this table, so the error for an unknown scheme and `kurama inventory`
/// name exactly what parses.
const SCHEMES: [(&str, SchemeParser); 4] = [
    ("op", |value, _| {
        Ok(SecretRef::OnePassword(value.to_owned()))
    }),
    (AwsSecretStore::SecretsManager.scheme(), |_, rest| {
        aws(AwsSecretStore::SecretsManager, rest)
    }),
    (AwsSecretStore::ParameterStore.scheme(), |_, rest| {
        aws(AwsSecretStore::ParameterStore, rest)
    }),
    (KEYCHAIN, |_, rest| {
        if rest.is_empty() {
            return Err("keychain://: the name of the [auth.*] is missing".to_owned());
        }
        Ok(SecretRef::Keychain(rest.to_owned()))
    }),
];

const KEYCHAIN: &str = "keychain";

impl SecretRef {
    /// The schemes `parse` reads as a reference.
    pub fn schemes() -> impl Iterator<Item = &'static str> {
        SCHEMES.iter().map(|(scheme, _)| *scheme)
    }

    /// A configured value: a known scheme is a reference, anything that is not
    /// shaped like a scheme is the value itself, and a scheme kurama does not
    /// know is an error -- otherwise `aws-secret://` (an `s` short of the real
    /// one) would pass silently as a literal password.
    pub fn parse(value: &str) -> Result<Self, String> {
        let Some(scheme) = scheme_of(value) else {
            return Ok(Self::Literal(value.to_owned()));
        };
        let rest = &value[scheme.len() + "://".len()..];
        match SCHEMES.iter().find(|(known, _)| *known == scheme) {
            Some((_, parser)) => parser(value, rest),
            None => {
                let known: Vec<String> =
                    Self::schemes().map(|known| format!("{known}://")).collect();
                Err(format!(
                    "unknown secret reference scheme \"{scheme}://\"; kurama reads {}",
                    known.join(", ")
                ))
            }
        }
    }

    /// Whether `parse` takes `text` for the value itself.
    pub fn is_value(text: &str) -> bool {
        scheme_of(text).is_none()
    }

    /// Whether the value is a reference rather than the secret itself. A
    /// `[db.*]` password has to be one: a literal lives in the file and in
    /// every backup of it.
    pub fn is_reference(&self) -> bool {
        !matches!(self, Self::Literal(_))
    }

    /// What config.toml says for the key pasted for `[auth.<name>]`.
    pub fn name_pasted_key(name: &str) -> String {
        format!("{KEYCHAIN}://{name}")
    }

    /// Refuses the key of another source in `[auth.<name>]`: `kurama login`
    /// and `logout` put and remove one under the name they are given, and one
    /// source losing the key of another would surprise both.
    pub fn check_owner(&self, name: &str) -> Result<(), String> {
        match self {
            Self::Keychain(owner) if owner != name => Err(format!(
                "keychain://{owner} is the key of [auth.{owner}]; the one of [auth.{name}] is keychain://{name}"
            )),
            Self::Keychain(_) | Self::OnePassword(_) | Self::Aws(_) | Self::Literal(_) => Ok(()),
        }
    }

    /// What `[auth.*]` reads its `token` and `client_secret` with: the one
    /// place a pasted key can be named.
    pub fn deserialize_or_pasted<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Self>, D::Error> {
        parse_written(deserializer).map(Some)
    }
}

fn parse_written<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<SecretRef, D::Error> {
    let value = <String as serde::Deserialize>::deserialize(deserializer)?;
    SecretRef::parse(&value).map_err(serde::de::Error::custom)
}

fn aws(store: AwsSecretStore, rest: &str) -> Result<SecretRef, String> {
    parse_aws(store, rest).map(|reference| SecretRef::Aws(Box::new(reference)))
}

/// The scheme of `<scheme>://...`, when the value is shaped like that. A
/// scheme is RFC 3986's: a letter, then letters, digits, `+`, `-` and `.`.
fn scheme_of(value: &str) -> Option<&str> {
    let (scheme, _) = value.split_once("://")?;
    let mut characters = scheme.chars();
    if !characters.next()?.is_ascii_alphabetic() {
        return None;
    }
    characters
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        .then_some(scheme)
}

/// `<aws-profile>/<id>[?region=<region>][#<json-key>]`.
fn parse_aws(store: AwsSecretStore, rest: &str) -> Result<AwsSecretRef, String> {
    let scheme = store.scheme();
    let (head, json_key) = match rest.split_once('#') {
        Some(_) if store == AwsSecretStore::ParameterStore => {
            return Err(format!(
                "{scheme}:// reads one parameter and has no #<json-key>; \
                 use aws-secrets:// for a JSON secret"
            ));
        }
        Some((_, "")) => {
            return Err(format!("{scheme}://: the #<json-key> must not be empty"));
        }
        Some((head, key)) => (head, Some(key.to_owned())),
        None => (rest, None),
    };
    let (locator, query_region) = match head.split_once('?') {
        Some((locator, query)) => (locator, Some(parse_region_query(scheme, query)?)),
        None => (head, None),
    };
    let (aws_profile, id) = locator.split_once('/').ok_or_else(|| {
        format!("{scheme}:// needs an AWS profile and an id: {scheme}://<aws-profile>/<id>")
    })?;
    if aws_profile.is_empty() {
        return Err(format!("{scheme}://: the AWS profile must not be empty"));
    }
    if id.is_empty() {
        return Err(format!(
            "{scheme}://: the id after the AWS profile is empty"
        ));
    }
    // An ARN carries the region; a reference that also names one has to agree,
    // because there is no telling which of the two the writer meant.
    let region = match (arn_region(id), query_region) {
        (Some(arn), Some(query)) if arn != query => {
            return Err(format!(
                "{scheme}://: the ARN is in {arn} and ?region={query} says otherwise"
            ));
        }
        (Some(arn), _) => Some(arn.to_owned()),
        (None, query) => query.map(str::to_owned),
    };
    let id = match store {
        // Parameter Store names every parameter from the root; a reference may
        // leave the leading `/` out, because the scheme's own `/` is right
        // before it. An ARN is already whole, and a `/` in front of one names
        // no parameter at all -- which is what the id is asked, rather than
        // whether it carries a region, so an ARN without one is still an ARN.
        // Every leading `/` goes, because `write` strips every leading `/`,
        // and a form that does not parse back to itself is a reference an
        // error line names and kurama cannot read.
        AwsSecretStore::ParameterStore if !id.starts_with("arn:") => {
            let name = id.trim_start_matches('/');
            if name.is_empty() {
                return Err(format!(
                    "{scheme}://: the id after the AWS profile is empty"
                ));
            }
            format!("/{name}")
        }
        _ => id.to_owned(),
    };
    Ok(AwsSecretRef {
        store,
        aws_profile: aws_profile.to_owned(),
        id,
        region,
        json_key,
    })
}

/// The query of a reference: `region=<region>` and nothing else.
fn parse_region_query<'a>(scheme: &str, query: &'a str) -> Result<&'a str, String> {
    match query.split_once('=') {
        // `&` is what separates pairs, so it cannot be inside the value: a
        // query whose first pair is `region=` is not a query that says only
        // `region=`, and the difference is a region nobody wrote reaching the
        // SDK instead of a CONFIG_INVALID with its line.
        Some(("region", region)) if !region.is_empty() && !region.contains('&') => Ok(region),
        _ => Err(format!(
            "{scheme}://: the only option is ?region=<region>, got \"?{query}\""
        )),
    }
}

/// The region field of an ARN (`arn:<partition>:<service>:<region>:...`), when
/// the id is one and names a region.
fn arn_region(id: &str) -> Option<&str> {
    let mut fields = id.strip_prefix("arn:")?.split(':');
    let (_partition, _service) = (fields.next()?, fields.next()?);
    fields.next().filter(|region| !region.is_empty())
}

impl std::fmt::Debug for SecretRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OnePassword(reference) => write!(f, "OnePassword({reference})"),
            Self::Aws(reference) => write!(f, "Aws({reference})"),
            Self::Keychain(name) => write!(f, "Keychain({name})"),
            Self::Literal(_) => f.write_str("Literal([REDACTED])"),
        }
    }
}

/// In configuration a secret is one string: a reference or the literal value.
/// Parsing at deserialization keeps a literal out of every `Debug` of the
/// configuration, and makes a misspelled scheme a `CONFIG_INVALID` with its
/// line instead of a password nobody notices. `keychain://` is refused here,
/// so wherever nobody could paste a key none is named; see
/// [`SecretRef::deserialize_or_pasted`].
impl<'de> serde::Deserialize<'de> for SecretRef {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match parse_written(deserializer)? {
            Self::Keychain(name) => Err(serde::de::Error::custom(format!(
                "keychain://{name} names a key a person pastes for the token or the client_secret of an [auth.*] and is read nowhere else; use op://, aws-secrets:// or aws-ssm:// here"
            ))),
            secret => Ok(secret),
        }
    }
}

impl serde::Serialize for SecretRef {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::OnePassword(value) => serializer.serialize_str(value),
            Self::Aws(reference) => serializer.collect_str(reference),
            Self::Keychain(name) => serializer.serialize_str(&Self::name_pasted_key(name)),
            // A literal is the secret itself. `Debug` redacts it because it
            // must not be printed; writing it out would print it, so writing
            // it out is refused rather than quietly undoing the redaction
            // three lines above.
            Self::Literal(_) => Err(serde::ser::Error::custom(
                "a literal secret is never written out; keep it in op://, aws-secrets:// or aws-ssm://",
            )),
        }
    }
}

/// Why a secret could not be read. The reader knows what happened; this is
/// what decides the error code and the exit code, so the shell does not have
/// to read a message to tell a refusal from an unreachable service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecretFailure {
    /// A person has to act: 1Password is not signed in, or the biometric
    /// prompt nobody answered was killed.
    NeedsAPerson,
    /// The reference names something that cannot be used, or the value is not
    /// what the reference says it is (binary, not JSON, no such key).
    Invalid,
    /// The service answered and refused; `not_found` when its code was the
    /// store's `not_found_code`.
    Rejected {
        store: AwsSecretStore,
        not_found: bool,
    },
    /// The service could not be reached, or the SDK failed.
    Unreachable,
}

#[cfg(test)]
#[path = "secret_ref_tests.rs"]
mod tests;
