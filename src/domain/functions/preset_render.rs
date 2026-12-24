//! A preset expanded against the configuration: the names, whether an existing `[auth.*]` is reused, the scopes it gets and the TOML to append, or the steps to what is still missing, for `preset setup`.
//!
//! [`plan_preset`] decides everything from the preset, what was given with
//! `--as` / `--auth-as` / `--set` and what the configuration already has,
//! and nothing else: it resolves no secret and reads no file. An existing
//! `[auth.*]` of the auth's name (the preset's, or `--auth-as`) is reused
//! only when its contract is the preset's --
//! kind, grant, issuer or endpoints, token header and format -- and a
//! `client_id` or secret reference given with `--set` is the one it holds;
//! references are compared as written. It gets the scopes it lacks. A value
//! the setup command carries from `--set`, `--as` or the vault is one shell
//! word, quoted when it needs to be.

use std::collections::BTreeMap;

use super::oauth::redirect_uri;
use super::operation_command::shell_quote;
use super::preset_inputs::check_inputs;
use crate::domain::types::preset::{AuthPresetKind, Preset, PresetEndpoints, PresetPlacement};
use crate::domain::types::{
    AuthSource, DEFAULT_TOKEN_FORMAT, DEFAULT_TOKEN_HEADER, EndpointSource, SecretRef,
    TokenPlacement,
};

/// Stands for the vault's name where the configuration has none.
pub const ANY_VAULT: &str = "<vault>";

/// What `--as`, `--auth-as` and `--set` asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PresetRequest {
    /// The `[api.*]` name; the preset's own when `None`.
    pub api_name: Option<String>,
    /// The `[auth.*]` name; the preset's own when `None`.
    pub auth_name: Option<String>,
    /// `--set key=value`, the last one of a key winning.
    pub inputs: BTreeMap<String, String>,
}

/// What the configuration already holds that the plan depends on.
#[derive(Debug, Clone, Copy)]
pub struct Existing<'a> {
    /// Every `[api.*]` name.
    pub apis: &'a [String],
    /// The `[auth.*]` of the auth name the plan uses, when there is one.
    pub auth: Option<&'a AuthSource>,
    /// `[onepassword] vault`, for the suggested `op://` references.
    pub vault: Option<&'a str>,
    /// The file the setup tells to append to.
    pub config_path: &'a str,
    /// A key a person pastes can be kept on this machine, so the setup asks
    /// for the one that is missing.
    pub keeps_keys: bool,
}

/// A refusal. `NotFound` is `PRESET_NOT_FOUND`, an auth named like an AWS
/// profile `CONFIG_INVALID` (the fix is `--auth-as` or ~/.aws/config), the
/// rest `ARGUMENT_INVALID`: `--set`, `--as` or `--auth-as` is what changes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PresetError {
    #[error("no preset is named {0}")]
    NotFound(String),
    #[error("preset {id} takes no input {key}; it takes {accepted}")]
    UnknownInput {
        id: String,
        key: String,
        accepted: String,
    },
    #[error("preset {id} needs {}; give each with --set <key>=<value>", keys.join(", "))]
    MissingInputs { id: String, keys: Vec<String> },
    /// A secret input given as the value itself, which is never kept.
    #[error("--set {key} must be a secret reference, not the value itself; the value is not shown")]
    LiteralSecret { key: String },
    /// See `preset_inputs`.
    #[error("--set {key} is refused: {why}")]
    InputRefused { key: String, why: String },
    #[error("[api.{name}] is already in {path}")]
    ApiTaken { name: String, path: String },
    #[error("[auth.{name}] in {path} cannot be reused by preset {id}: {reason}")]
    AuthIncompatible {
        name: String,
        path: String,
        id: String,
        reason: String,
    },
}

impl PresetError {
    pub fn hint(&self) -> &'static str {
        match self {
            Self::NotFound(_) => "run `kurama preset` to list the presets",
            Self::UnknownInput { .. } | Self::MissingInputs { .. } => {
                "`kurama preset --json` lists each preset's inputs and its setup page; the `next` of `kurama preset setup <ID>`'s configure step says how to make the missing ones"
            }
            Self::LiteralSecret { .. } => {
                "leave the secret out: in a terminal the setup asks for it without showing it. Or give op://<vault>/<item>/<field>, aws-secrets://<aws-profile>/<secret-id> or aws-ssm://<aws-profile>/<parameter-name>; the file was not changed"
            }
            Self::InputRefused { .. } => "fix the input; the file was not changed",
            Self::ApiTaken { .. } => "give the new API another name with --as <name>",
            Self::AuthIncompatible { .. } => {
                "give the auth another name with --auth-as <name>, replace that [auth.*] with `kurama config set --file`, or remove it with `kurama config remove`"
            }
        }
    }
}

/// Whether the preset's `[auth.*]` is written or the file's is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthAction {
    Add,
    Reuse,
}

impl AuthAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Reuse => "reuse",
        }
    }
}

/// The preset expanded against the configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresetPlan {
    pub id: &'static str,
    pub api: String,
    pub auth: String,
    pub auth_action: AuthAction,
    /// What is done by hand at the provider: the credential, unless the auth
    /// is reused, and what the API itself needs.
    pub at_provider: Vec<String>,
    /// How to keep the credential's secret in 1Password, when there is one
    /// to keep.
    pub store: Option<String>,
    /// What is done by hand, then the command to run with every input; a step
    /// may span lines.
    pub setup: Vec<String>,
    /// That command alone.
    pub command: String,
    /// The scopes a reused auth gets in the same save.
    pub scopes: Option<AddedScopes>,
    /// The TOML to append: provenance comment, then the sections. The
    /// inputs it still needs when some were not given.
    pub fragment: Result<String, PresetError>,
}

/// Scopes the preset asks for that a reused auth lacks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddedScopes {
    pub new: Vec<&'static str>,
    /// What it means for whoever uses the auth already, when a person signs
    /// in with it: the token is for the scopes it had.
    pub login_again: Option<String>,
}

/// Expand `preset` for `request` against `existing`. `today` is the date the
/// provenance comment records (`2026-09-26`).
pub fn plan_preset(
    preset: &'static Preset,
    request: &PresetRequest,
    existing: &Existing,
    today: &str,
) -> Result<PresetPlan, PresetError> {
    let request = &PresetRequest {
        inputs: check_inputs(preset, &request.inputs)?,
        ..request.clone()
    };
    let api = request.api_name(preset).to_owned();
    let auth = request.auth_name(preset).to_owned();
    if existing.apis.contains(&api) {
        return Err(PresetError::ApiTaken {
            name: api,
            path: existing.config_path.to_owned(),
        });
    }
    let (auth_action, scopes) = match existing.auth {
        None => (AuthAction::Add, None),
        Some(source) => {
            let reason = incompatibility(preset, &request.inputs, source);
            if let Some(reason) = reason {
                return Err(PresetError::AuthIncompatible {
                    name: auth,
                    path: existing.config_path.to_owned(),
                    id: preset.id.to_owned(),
                    reason,
                });
            }
            (AuthAction::Reuse, added_scopes(preset, source, &auth))
        }
    };
    let by_hand = steps_by_hand(preset, &auth, auth_action);
    let (setup, command) = setup_steps(preset, request, existing, auth_action, &by_hand);
    Ok(PresetPlan {
        id: preset.id,
        api,
        auth,
        auth_action,
        at_provider: by_hand.create.into_iter().chain(by_hand.api).collect(),
        store: by_hand.store,
        setup,
        command,
        scopes,
        fragment: fragment(preset, request, auth_action, today),
    })
}

impl PresetRequest {
    /// The `[api.*]` name the plan uses: `--as`, else the preset's.
    pub fn api_name<'a>(&'a self, preset: &'a Preset) -> &'a str {
        self.api_name.as_deref().unwrap_or(preset.api.name)
    }

    /// The `[auth.*]` name the plan uses: `--auth-as`, else the preset's.
    pub fn auth_name<'a>(&'a self, preset: &'a Preset) -> &'a str {
        self.auth_name.as_deref().unwrap_or(preset.auth.name)
    }
}

/// The 1Password item for the secret of `[auth.<auth>]`: one for each account,
/// without the parentheses and spaces an `op://` reference cannot name.
pub fn item_name(auth: &str) -> String {
    format!("kurama-{auth}")
}

/// Every input key a preset declares, in its order.
pub fn input_keys(preset: &Preset) -> Vec<&'static str> {
    preset.inputs.iter().map(|input| input.key).collect()
}

/// Why `source` is not the auth `preset` needs, or `None` when it is.
fn incompatibility(
    preset: &Preset,
    inputs: &BTreeMap<String, String>,
    source: &AuthSource,
) -> Option<String> {
    let given = |template: &str| template_value(template, inputs);
    let differs = |key: &str| format!("the {key} given is not the one it holds");
    match (&preset.auth.kind, source) {
        (
            AuthPresetKind::OAuth {
                grant_type,
                endpoints,
                client_id,
                client_secret,
                ..
            },
            AuthSource::OAuth(client),
        ) => {
            if client.grant_type != *grant_type {
                return Some(format!(
                    "it uses grant_type = \"{}\", the preset \"{}\"",
                    client.grant_type.as_str(),
                    grant_type.as_str()
                ));
            }
            if !same_endpoints(endpoints, &client.endpoints, inputs) {
                return Some("its issuer or endpoints are not the preset's".to_owned());
            }
            if given(client_id).is_some_and(|value| value != client.client_id) {
                return Some(differs("client_id"));
            }
            let secret = client_secret.and_then(given);
            if secret.is_some_and(|value| !same_reference(&value, client.client_secret.as_ref())) {
                return Some(differs("client_secret"));
            }
            None
        }
        (AuthPresetKind::Token { token, placement }, AuthSource::Token(source)) => {
            if let Some(reason) = placement_difference(placement, &source.placement, inputs) {
                return Some(reason);
            }
            if given(token).is_some_and(|value| !same_reference(&value, Some(&source.token))) {
                return Some(differs("secret"));
            }
            None
        }
        (kind, source) => Some(format!(
            "it holds {}, and this provider signs in {}",
            match source {
                AuthSource::Token(_) => "a token",
                AuthSource::OAuth(_) => "an OAuth client",
                AuthSource::Secrets(_) => "secrets for a command",
            },
            kind.sign_in()
        )),
    }
}

/// Why `source` puts the credential somewhere else than `preset` would, or
/// `None` when it puts it in the same place. A username the inputs do not
/// fill in is not compared: reusing the auth needs no `--set` for it.
fn placement_difference(
    preset: &PresetPlacement,
    source: &TokenPlacement,
    inputs: &BTreeMap<String, String>,
) -> Option<String> {
    match (preset, source) {
        (
            PresetPlacement::Header { header, format },
            TokenPlacement::Header { name, format: held },
        ) => {
            let (header, format) = (
                header.unwrap_or(DEFAULT_TOKEN_HEADER),
                format.unwrap_or(DEFAULT_TOKEN_FORMAT),
            );
            (name != header || held != format).then(|| {
                format!("it sends the token as {name}: {held}, the preset as {header}: {format}")
            })
        }
        (PresetPlacement::Basic { username }, TokenPlacement::Basic { username: held }) => {
            template_value(username, inputs)
                .is_some_and(|value| value != *held)
                .then(|| "the username given is not the one it holds".to_owned())
        }
        (PresetPlacement::Query { param }, TokenPlacement::Query { param: held })
            if param == held =>
        {
            None
        }
        _ => Some(format!(
            "it sends the token as {}, the preset as {}",
            source.summary(),
            preset.summary()
        )),
    }
}

/// `template` with the given inputs, when every one it names was given.
fn template_value(template: &str, inputs: &BTreeMap<String, String>) -> Option<String> {
    let names = template_variables(template);
    names
        .iter()
        .all(|name| inputs.contains_key(name))
        .then(|| fill(template, |name| inputs.get(name).cloned()))
}

/// The two references are the same as written; nothing is resolved.
fn same_reference(given: &str, held: Option<&SecretRef>) -> bool {
    match (SecretRef::parse(given), held) {
        (Ok(given), Some(held)) => &given == held,
        _ => false,
    }
}

fn same_endpoints(
    preset: &PresetEndpoints,
    held: &EndpointSource,
    inputs: &BTreeMap<String, String>,
) -> bool {
    let value = |template: &str| fill(template, |name| inputs.get(name).cloned());
    match (preset, held) {
        (PresetEndpoints::Issuer(issuer), EndpointSource::Issuer(held)) => {
            value(issuer).trim_end_matches('/') == held.trim_end_matches('/')
        }
        (
            PresetEndpoints::Explicit {
                auth_url,
                token_url,
                device_auth_url,
            },
            EndpointSource::Explicit(held),
        ) => {
            value(token_url) == held.token_url
                && auth_url.map(value) == held.auth_url
                && device_auth_url.map(value) == held.device_auth_url
        }
        _ => false,
    }
}

/// The scopes the preset asks for that a reused OAuth auth lacks; none for
/// a token auth.
fn added_scopes(preset: &Preset, source: &AuthSource, auth: &str) -> Option<AddedScopes> {
    let (AuthPresetKind::OAuth { scopes, .. }, AuthSource::OAuth(client)) =
        (&preset.auth.kind, source)
    else {
        return None;
    };
    let held = |scope: &&str| client.scopes.iter().any(|held| held == scope);
    let new: Vec<&str> = scopes.iter().copied().filter(|s| !held(s)).collect();
    let login_again = client
        .grant_type
        .needs_human()
        .then(|| format!("What uses [auth.{auth}] needs `kurama login {auth}` again."));
    (!new.is_empty()).then_some(AddedScopes { new, login_again })
}

/// The steps before the sections can be written, in their order.
struct ByHand {
    create: Option<String>,
    store: Option<String>,
    api: Vec<String>,
}

/// The preset's own steps, filled in. A reused auth has its credential.
fn steps_by_hand(preset: &Preset, auth: &str, auth_action: AuthAction) -> ByHand {
    let redirect = match &preset.auth.kind {
        AuthPresetKind::OAuth { redirect_port, .. } => {
            redirect_port.map(redirect_uri).unwrap_or_default()
        }
        AuthPresetKind::Token { .. } => String::new(),
    };
    let filled = |step: &str| {
        fill(step, |name| {
            Some(match name {
                "docs_url" => preset.docs_url.to_owned(),
                "redirect_uri" => redirect.clone(),
                "item" => item_name(auth),
                _ => return None,
            })
        })
    };
    let is_new = auth_action == AuthAction::Add;
    ByHand {
        create: is_new.then(|| filled(preset.auth.create)),
        store: preset.auth.store.filter(|_| is_new).map(filled),
        api: preset.setup.iter().map(|step| filled(step)).collect(),
    }
}

/// The steps done by hand, then the command that appends the TOML, and that
/// command.
fn setup_steps(
    preset: &Preset,
    request: &PresetRequest,
    existing: &Existing,
    auth_action: AuthAction,
    by_hand: &ByHand,
) -> (Vec<String>, String) {
    let vault = existing.vault.unwrap_or(ANY_VAULT);
    let item = item_name(request.auth_name(preset));
    let missing = preset.secret_input().filter(|(input, _)| {
        needed_inputs(preset, auth_action).contains(&input.key)
            && !request.inputs.contains_key(input.key)
    });
    let asks_for = missing.filter(|_| existing.keeps_keys);
    let store = by_hand.store.iter().filter(|_| asks_for.is_none());
    let credential = by_hand.create.iter().chain(store);
    let mut steps: Vec<String> = credential.chain(&by_hand.api).cloned().collect();
    let mut command = format!("kurama preset setup {}", preset.id);
    if let Some(name) = &request.api_name {
        command.push_str(&format!(" --as {}", shell_quote(name)));
    }
    if let Some(name) = &request.auth_name {
        command.push_str(&format!(" --auth-as {}", shell_quote(name)));
    }
    for key in needed_inputs(preset, auth_action) {
        let input = preset
            .input(key)
            .expect("a template names a declared input");
        let value = match (request.inputs.get(key), &input.secret) {
            (Some(value), _) => value.clone(),
            (None, Some(_)) if asks_for.is_some() => continue,
            (None, Some(secret)) => format!("op://{vault}/{item}/{}", secret.field),
            (None, None) => format!("<{}>", key.replace('_', "-")),
        };
        command.push_str(&format!(
            " --set {}",
            shell_quote(&format!("{key}={value}"))
        ));
    }
    let path = existing.config_path;
    let Some((input, secret)) = asks_for else {
        steps.push(format!(
            "Set it up -- append the sections to {path}, check them and try the credential:\n{command}"
        ));
        return (steps, command);
    };
    let noun = secret.noun;
    let reference = format!("{}=op://{vault}/{item}/{}", input.key, secret.field);
    steps.push(format!(
        "Where 1Password or AWS has the {noun} already, name it: add --set {} to the command below",
        shell_quote(&reference)
    ));
    steps.push(format!(
        "Set it up -- in a terminal, where it asks for the {noun} without showing it, keeps it on this machine and appends the sections to {path}:\n{command}"
    ));
    (steps, command)
}

/// The inputs the sections a plan writes name, in declaration order.
fn needed_inputs(preset: &Preset, auth_action: AuthAction) -> Vec<&'static str> {
    let mut named = template_variables(preset.api.base_url);
    if let Some(spec) = preset.api.spec {
        named.extend(template_variables(spec.value()));
    }
    if auth_action == AuthAction::Add {
        named.extend(auth_templates(&preset.auth.kind).flat_map(template_variables));
    }
    input_keys(preset)
        .into_iter()
        .filter(|key| named.iter().any(|name| name == key))
        .collect()
}

/// Every templated value of an auth preset.
pub fn auth_templates(kind: &AuthPresetKind) -> impl Iterator<Item = &'static str> {
    let values: Vec<&'static str> = match kind {
        AuthPresetKind::OAuth {
            endpoints,
            client_id,
            client_secret,
            ..
        } => {
            let mut values = vec![*client_id];
            values.extend(*client_secret);
            match endpoints {
                PresetEndpoints::Issuer(issuer) => values.push(*issuer),
                PresetEndpoints::Explicit {
                    auth_url,
                    token_url,
                    device_auth_url,
                } => {
                    values.push(*token_url);
                    values.extend(*auth_url);
                    values.extend(*device_auth_url);
                }
            }
            values
        }
        AuthPresetKind::Token { token, placement } => match placement {
            PresetPlacement::Basic { username } => vec![*token, *username],
            PresetPlacement::Header { .. } | PresetPlacement::Query { .. } => vec![*token],
        },
    };
    values.into_iter()
}

/// The TOML to append, or the inputs it still needs.
fn fragment(
    preset: &Preset,
    request: &PresetRequest,
    auth_action: AuthAction,
    today: &str,
) -> Result<String, PresetError> {
    let inputs = &request.inputs;
    let missing: Vec<String> = needed_inputs(preset, auth_action)
        .into_iter()
        .filter(|key| !inputs.contains_key(*key))
        .map(str::to_owned)
        .collect();
    if !missing.is_empty() {
        return Err(PresetError::MissingInputs {
            id: preset.id.to_owned(),
            keys: missing,
        });
    }
    let value = |template: &str| quote(&fill(template, |name| inputs.get(name).cloned()));
    let mut out = format!(
        "# kurama preset: {} (kurama {}, {today})\n# setup: {}\n",
        preset.id,
        env!("CARGO_PKG_VERSION"),
        preset.docs_url
    );
    if auth_action == AuthAction::Add {
        let auth = &preset.auth;
        out.push_str(&format!("[auth.{}]\n", request.auth_name(preset)));
        match &auth.kind {
            AuthPresetKind::OAuth {
                grant_type,
                endpoints,
                client_id,
                client_secret,
                scopes,
                redirect_port,
            } => {
                out.push_str("kind = \"oauth\"\n");
                out.push_str(&format!("grant_type = \"{}\"\n", grant_type.as_str()));
                match endpoints {
                    PresetEndpoints::Issuer(issuer) => {
                        out.push_str(&format!("issuer = {}\n", value(issuer)));
                    }
                    PresetEndpoints::Explicit {
                        auth_url,
                        token_url,
                        device_auth_url,
                    } => {
                        if let Some(url) = auth_url {
                            out.push_str(&format!("auth_url = {}\n", value(url)));
                        }
                        out.push_str(&format!("token_url = {}\n", value(token_url)));
                        if let Some(url) = device_auth_url {
                            out.push_str(&format!("device_auth_url = {}\n", value(url)));
                        }
                    }
                }
                out.push_str(&format!("client_id = {}\n", value(client_id)));
                if let Some(secret) = client_secret {
                    out.push_str(&format!("client_secret = {}\n", value(secret)));
                }
                let scopes = quote_list(scopes.iter().copied());
                out.push_str(&format!("scopes = {scopes}\n"));
                if let Some(port) = redirect_port {
                    out.push_str(&format!("redirect_port = {port}\n"));
                }
            }
            AuthPresetKind::Token { token, placement } => {
                out.push_str("kind = \"token\"\n");
                out.push_str(&format!("token = {}\n", value(token)));
                match placement {
                    PresetPlacement::Header { header, format } => {
                        if let Some(header) = header {
                            out.push_str(&format!("header = {}\n", quote(header)));
                        }
                        if let Some(format) = format {
                            out.push_str(&format!("format = {}\n", quote(format)));
                        }
                    }
                    PresetPlacement::Basic { username } => {
                        out.push_str(&format!("username = {}\n", value(username)));
                    }
                    PresetPlacement::Query { param } => {
                        out.push_str(&format!("query = {}\n", quote(param)));
                    }
                }
            }
        }
        if let Some(env_var) = auth.env_var {
            out.push_str(&format!("env_var = {}\n", quote(env_var)));
        }
        out.push('\n');
    }
    let api = &preset.api;
    out.push_str(&format!("[api.{}]\n", request.api_name(preset)));
    out.push_str(&format!("description = {}\n", quote(api.description)));
    out.push_str(&format!("base_url = {}\n", value(api.base_url)));
    out.push_str(&format!("auth = {}\n", quote(request.auth_name(preset))));
    if let Some(spec) = api.spec {
        out.push_str(&format!("{} = {}\n", spec.key(), value(spec.value())));
    }
    if !api.headers.is_empty() {
        let headers: Vec<String> = api
            .headers
            .iter()
            .map(|(name, value)| format!("{} = {}", quote(name), quote(value)))
            .collect();
        out.push_str(&format!("headers = {{ {} }}\n", headers.join(", ")));
    }
    Ok(out)
}

/// The `{name}` variables of a template, in order: a brace, then letters,
/// digits and `_`, then a brace. JSON in an example (`{"query"`) is not one.
pub fn template_variables(template: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        let length = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(after.len());
        if length > 0 && after[length..].starts_with('}') {
            names.push(after[..length].to_owned());
        }
        rest = after;
    }
    names
}

/// `template` with each variable `value` knows replaced; the others stay.
fn fill(template: &str, value: impl Fn(&str) -> Option<String>) -> String {
    let mut out = template.to_owned();
    for name in template_variables(template) {
        if let Some(text) = value(&name) {
            out = out.replace(&format!("{{{name}}}"), &text);
        }
    }
    out
}

/// A TOML array of strings.
fn quote_list<'a>(values: impl Iterator<Item = &'a str>) -> String {
    let quoted: Vec<String> = values.map(quote).collect();
    format!("[{}]", quoted.join(", "))
}

/// A TOML basic string.
fn quote(value: &str) -> String {
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
#[path = "preset_render_tests.rs"]
mod tests;
