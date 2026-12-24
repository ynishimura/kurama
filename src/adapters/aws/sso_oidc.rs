//! The requests of a sign-in to IAM Identity Center: register kurama as a client, have a person approve it, and get the login for that. A login that has ended is renewed here too.

use std::time::Duration;

use aws_config::SdkConfig;
use aws_config::timeout::TimeoutConfig;
use aws_sdk_ssooidc::Client;
use aws_sdk_ssooidc::config::endpoint::{DefaultResolver, Params, ResolveEndpoint};
use aws_sdk_ssooidc::error::SdkError;
use aws_sdk_ssooidc::operation::create_token::CreateTokenOutput;
use aws_sdk_ssooidc::operation::create_token::builders::CreateTokenFluentBuilder;

use super::config_builder::AwsConfigBuilder;
use super::sso_cache::LoginFile;
use crate::adapters::clock;
use crate::adapters::utils::error_chain::causes;
use crate::domain::functions::oauth::{build_authorization_url, pkce_challenge};
use crate::domain::functions::openapi::sanitize_text;
use crate::domain::types::{SsoPortal, TimeDelta, Timestamp};
use crate::ports::StsError;
use zeroize::Zeroizing;

/// The path IAM Identity Center takes for a redirect to this machine.
pub const REDIRECT_PATH: &str = "/oauth/callback";
const DEVICE_CODE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
/// What a login needs to get the credentials of a role.
const ACCOUNT_ACCESS: &str = "sso:account:access";

/// How long one request may take, with its retries. Other runs wait for the end
/// of a renewal.
const OPERATION_TIMEOUT: Duration = Duration::from_secs(30);

pub struct SsoOidc {
    client: Client,
    settings: SdkConfig,
    portal: SsoPortal,
}

/// kurama as IAM Identity Center knows it for one sign-in. No `Debug`.
pub struct Registration {
    id: String,
    secret: Zeroizing<String>,
    until: Timestamp,
}

/// The page on which a person enters `user_code`, on any machine. No `Debug`.
pub struct DeviceCode {
    code: Zeroizing<String>,
    pub user_code: String,
    pub page: String,
    /// The page with the code in it.
    pub filled_page: String,
    pub interval: u64,
}

pub enum DevicePoll {
    Approved(LoginFile),
    Pending,
    SlowDown,
    /// The person did not approve it, and why.
    Ended(&'static str),
}

impl SsoOidc {
    /// The requests of a sign-in for `profile` follow its settings: where a
    /// login goes is not for `default` to say.
    pub async fn new(profile: &str, portal: &SsoPortal) -> Self {
        let settings = (AwsConfigBuilder::new())
            .with_profile(profile)
            .with_region(Some(&portal.region))
            .build()
            .await;
        let timeouts = TimeoutConfig::builder().operation_timeout(OPERATION_TIMEOUT);
        let config = aws_sdk_ssooidc::config::Builder::from(&settings)
            .timeout_config(timeouts.build())
            .build();
        Self {
            client: Client::from_conf(config),
            settings,
            portal: portal.clone(),
        }
    }

    /// The legacy form asks for no scopes: a login with them ends after an hour,
    /// and the AWS tools renew the one of a session alone.
    fn scopes(&self) -> Vec<String> {
        match (&self.portal.session, self.portal.scopes.as_slice()) {
            (None, _) => vec![],
            (Some(_), []) => vec![ACCOUNT_ACCESS.into()],
            (Some(_), scopes) => scopes.to_vec(),
        }
    }

    pub async fn register_for_redirect(&self) -> Result<Registration, StsError> {
        // Without the port, as only the listener knows it.
        let request = (self.client.register_client())
            .grant_types("authorization_code")
            .redirect_uris(format!("http://127.0.0.1{REDIRECT_PATH}"))
            .issuer_url(&self.portal.start_url);
        self.register(request).await
    }

    pub async fn register_for_device(&self) -> Result<Registration, StsError> {
        let request = self.client.register_client().grant_types(DEVICE_CODE_GRANT);
        self.register(request).await
    }

    async fn register(
        &self,
        request: aws_sdk_ssooidc::operation::register_client::builders::RegisterClientFluentBuilder,
    ) -> Result<Registration, StsError> {
        let scopes = self.scopes();
        let answer = request
            .client_name("kurama")
            .client_type("public")
            .grant_types("refresh_token")
            .set_scopes((!scopes.is_empty()).then_some(scopes))
            .send()
            .await
            .map_err(|error| self.failed(&error))?;
        let until = Timestamp::from_timestamp(answer.client_secret_expires_at, 0);
        match (answer.client_id, answer.client_secret, until) {
            (Some(id), Some(secret), Some(until)) => Ok(Registration {
                id,
                secret: Zeroizing::new(secret),
                until,
            }),
            _ => Err(self.incomplete()),
        }
    }

    /// The page of the browser. It asks the person to approve kurama and leads
    /// back to `redirect_uri` with a code.
    pub async fn authorization_url(
        &self,
        registration: &Registration,
        redirect_uri: &str,
        state: &str,
        verifier: &str,
    ) -> Result<String, StsError> {
        let params = Params::builder()
            .region(&self.portal.region)
            .set_endpoint(self.settings.endpoint_url().map(str::to_owned))
            .set_use_fips(self.settings.use_fips())
            .set_use_dual_stack(self.settings.use_dual_stack())
            .build();
        let page = async {
            let endpoint = DefaultResolver::new()
                .resolve_endpoint(&params.map_err(|error| error.to_string())?)
                .await
                .map_err(|error| causes(&*error))?;
            let page = format!("{}/authorize", endpoint.url());
            let mut page = url::Url::parse(&page).map_err(|error| error.to_string())?;
            // The name RFC 6749 gives it is `scope`.
            page.query_pairs_mut()
                .append_pair("scopes", &self.scopes().join(" "));
            let challenge = pkce_challenge(verifier);
            let id = &registration.id;
            build_authorization_url(page.as_str(), id, redirect_uri, &[], state, &challenge)
        };
        page.await.map_err(|error| self.did_not_sign_in(&error))
    }

    /// The login for the code of the redirect.
    pub async fn redeem(
        &self,
        registration: &Registration,
        code: &str,
        redirect_uri: &str,
        verifier: &str,
    ) -> Result<LoginFile, StsError> {
        let request = (self.token_request(registration))
            .grant_type("authorization_code")
            .code(code)
            .redirect_uri(redirect_uri)
            .code_verifier(verifier);
        let answer = request.send().await.map_err(|error| self.failed(&error))?;
        self.login_of(answer, registration)
    }

    pub async fn start_device(&self, registration: &Registration) -> Result<DeviceCode, StsError> {
        let request = (self.client.start_device_authorization())
            .client_id(&registration.id)
            .client_secret(registration.secret.as_str())
            .start_url(&self.portal.start_url);
        let answer = request.send().await.map_err(|error| self.failed(&error))?;
        let interval = u64::try_from(answer.interval).unwrap_or_default().max(1);
        match (
            answer.device_code,
            answer.user_code,
            answer.verification_uri,
            answer.verification_uri_complete,
        ) {
            (Some(code), Some(user_code), Some(page), Some(filled_page)) => Ok(DeviceCode {
                code: Zeroizing::new(code),
                user_code: sanitize_text(&user_code),
                page: sanitize_text(&page),
                filled_page: sanitize_text(&filled_page),
                interval,
            }),
            _ => Err(self.incomplete()),
        }
    }

    pub async fn poll_device(
        &self,
        registration: &Registration,
        device: &DeviceCode,
    ) -> Result<DevicePoll, StsError> {
        let request = (self.token_request(registration))
            .grant_type(DEVICE_CODE_GRANT)
            .device_code(device.code.as_str());
        match request.send().await {
            Ok(answer) => Ok(DevicePoll::Approved(self.login_of(answer, registration)?)),
            Err(error) => match error.as_service_error() {
                Some(refusal) if refusal.is_authorization_pending_exception() => {
                    Ok(DevicePoll::Pending)
                }
                Some(refusal) if refusal.is_slow_down_exception() => Ok(DevicePoll::SlowDown),
                Some(refusal) if refusal.is_access_denied_exception() => {
                    Ok(DevicePoll::Ended("was refused"))
                }
                Some(refusal) if refusal.is_expired_token_exception() => {
                    Ok(DevicePoll::Ended("took longer than its code is valid"))
                }
                _ => Err(self.failed(&error)),
            },
        }
    }

    /// The login that takes the place of `ended`; `None` when IAM Identity
    /// Center renews it no more, as the session behind it is over.
    pub async fn renew(&self, ended: LoginFile) -> Result<Option<LoginFile>, StsError> {
        let request = (self.client.create_token())
            .grant_type("refresh_token")
            .set_client_id(ended.client_id.clone())
            .set_client_secret(ended.client_secret.as_deref().cloned())
            .set_refresh_token(ended.refresh_token.as_deref().cloned());
        match request.send().await {
            Ok(answer) => self.with_token(answer, ended).map(Some),
            Err(error) => {
                let status = error.raw_response().map(|answer| answer.status().as_u16());
                match status {
                    Some(400..=403) => Ok(None),
                    _ => Err(self.failed(&error)),
                }
            }
        }
    }

    fn token_request(&self, registration: &Registration) -> CreateTokenFluentBuilder {
        (self.client.create_token())
            .client_id(&registration.id)
            .client_secret(registration.secret.as_str())
    }

    fn login_of(
        &self,
        answer: CreateTokenOutput,
        registration: &Registration,
    ) -> Result<LoginFile, StsError> {
        let client = LoginFile {
            start_url: Some(self.portal.start_url.clone()),
            region: Some(self.portal.region.clone()),
            access_token: Zeroizing::default(),
            expires_at: String::new(),
            refresh_token: None,
            client_id: Some(registration.id.clone()),
            client_secret: Some(registration.secret.clone()),
            registration_expires_at: Some(registration.until.utc_seconds()),
        };
        self.with_token(answer, client)
    }

    /// `client` with the tokens of `answer`, which need not replace the refresh
    /// token.
    fn with_token(
        &self,
        answer: CreateTokenOutput,
        client: LoginFile,
    ) -> Result<LoginFile, StsError> {
        let lifetime = TimeDelta::seconds(answer.expires_in.into());
        Ok(LoginFile {
            access_token: Zeroizing::new(answer.access_token.ok_or_else(|| self.incomplete())?),
            expires_at: (clock::now() + lifetime).utc_seconds(),
            refresh_token: (answer.refresh_token.map(Zeroizing::new)).or(client.refresh_token),
            ..client
        })
    }

    fn incomplete(&self) -> StsError {
        self.did_not_sign_in("the answer is incomplete")
    }

    /// What was answered, or why nothing was.
    fn failed<E: std::error::Error + 'static>(&self, error: &SdkError<E>) -> StsError {
        let described = error
            .raw_response()
            .and_then(|answer| answer.body().bytes())
            .and_then(|body| serde_json::from_slice::<serde_json::Value>(body).ok())
            .and_then(|body| Some(sanitize_text(body.get("error_description")?.as_str()?)));
        self.did_not_sign_in(&described.unwrap_or_else(|| causes(error)))
    }

    fn did_not_sign_in(&self, why: &str) -> StsError {
        StsError::SignInFailed(format!(
            "IAM Identity Center ({}, {}) gave no login: {why}",
            self.portal.start_url, self.portal.region
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::utils::test_env;
    use wiremock::{Mock, MockServer, ResponseTemplate, matchers::any};

    #[tokio::test]
    #[serial_test::serial]
    async fn a_sign_in_goes_where_the_settings_of_its_profile_say() {
        let server = || async {
            let server = MockServer::start().await;
            let answer = serde_json::json!({
                "clientId": "id", "clientSecret": "secret", "clientSecretExpiresAt": 4_070_908_800_i64,
            });
            Mock::given(any())
                .respond_with(ResponseTemplate::new(200).set_body_json(answer))
                .mount(&server)
                .await;
            server
        };
        let (of_default, of_corp) = (server().await, server().await);
        let file = tempfile::NamedTempFile::new().unwrap();
        let settings = format!(
            "[default]\nendpoint_url = {}\n[profile corp]\nendpoint_url = {}\n",
            of_default.uri(),
            of_corp.uri()
        );
        std::fs::write(&file, settings).unwrap();
        let before = std::env::var_os("AWS_CONFIG_FILE");
        test_env::set("AWS_CONFIG_FILE", file.path());
        let portal = SsoPortal {
            session: None,
            start_url: "https://corp.awsapps.com/start".into(),
            region: "eu-west-1".into(),
            scopes: vec![],
        };
        let oidc = SsoOidc::new("corp", &portal).await;
        test_env::set_or_remove("AWS_CONFIG_FILE", before);

        let registration = oidc.register_for_redirect().await.ok().unwrap();
        assert_eq!(of_default.received_requests().await.unwrap().len(), 0);
        assert_eq!(of_corp.received_requests().await.unwrap().len(), 1);
        let page = (oidc.authorization_url(&registration, "http://127.0.0.1:1/", "state", "v"))
            .await
            .unwrap();
        assert!(
            page.starts_with(&format!("{}/authorize?", of_corp.uri())),
            "{page}"
        );
        // A service that takes a request and never answers ends the run.
        let timeouts = oidc.client.config().timeout_config().unwrap();
        assert_eq!(timeouts.operation_timeout(), Some(OPERATION_TIMEOUT));
    }
}
