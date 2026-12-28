//! What IAM Identity Center does for the login a person has: it lists the accounts and the roles in them that the person may use, and ends the login. What the portal answers is text of others: names lose what a terminal would act on, and a role whose name AWS would not take is left out.

use std::time::Duration;

use aws_config::retry::RetryConfig;
use aws_config::timeout::TimeoutConfig;
use aws_sdk_sso::Client;
use aws_sdk_sso::error::{ProvideErrorMetadata, SdkError};
use aws_sdk_sso::operation::logout::LogoutError;
use futures_util::future::join_all;
use zeroize::Zeroizing;

use super::config_builder::AwsConfigBuilder;
use super::sso_cache::read_login_file;
use crate::adapters::utils::error_chain::causes;
use crate::domain::functions::openapi::sanitize_text;
use crate::domain::types::SsoPortal;
use crate::domain::types::portal_role::{PortalAccount, PortalRole};
use crate::ports::StsError;

/// How long one page may take, with its retries.
const OPERATION_TIMEOUT: Duration = Duration::from_secs(30);
/// The portal answers a person with hundreds of accounts `TooManyRequests` now
/// and then.
const ATTEMPTS: u32 = 5;

/// The requests of a person who is logged in. No `Debug`: it holds the token.
pub struct SsoAccounts {
    client: Client,
    token: Zeroizing<String>,
}

impl SsoAccounts {
    pub async fn of_login(portal: &SsoPortal) -> Result<Self, StsError> {
        let login = read_login_file(portal)
            .ok_or_else(|| StsError::SignInFailed("the login is not there any more".into()))?;
        Ok(Self::with_token(None, portal, login.access_token).await)
    }

    /// The requests of `profile`, where there is one yet.
    pub async fn with_token(
        profile: Option<&str>,
        portal: &SsoPortal,
        token: Zeroizing<String>,
    ) -> Self {
        let settings = AwsConfigBuilder::of_portal(profile, portal).build().await;
        let timeouts = TimeoutConfig::builder().operation_timeout(OPERATION_TIMEOUT);
        let config = aws_sdk_sso::config::Builder::from(&settings)
            .timeout_config(timeouts.build())
            .retry_config(RetryConfig::standard().with_max_attempts(ATTEMPTS))
            .build();
        Self {
            client: Client::from_conf(config),
            token,
        }
    }

    /// End the session behind the login. One it does not know is over already.
    pub async fn log_out(&self) -> Result<(), StsError> {
        let request = self.client.logout().access_token(&*self.token);
        match request.send().await {
            Err(error) if !is_unauthorized(&error) => Err(failed("end the session", &error)),
            _ => Ok(()),
        }
    }

    /// Every account, in the order of their names.
    pub async fn list_accounts(&self) -> Result<Vec<PortalAccount>, StsError> {
        let request = self.client.list_accounts().access_token(&*self.token);
        let answered = request.into_paginator().items().send();
        let found = (answered.collect::<Result<Vec<_>, _>>().await)
            .map_err(|error| failed("list the accounts", &error))?;
        let mut accounts: Vec<_> = found
            .into_iter()
            .filter_map(|account| {
                let id = account.account_id.filter(|id| is_account_id(id))?;
                let name = sanitize_text(account.account_name.as_deref().unwrap_or_default());
                Some(PortalAccount { id, name })
            })
            .collect();
        accounts.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        Ok(accounts)
    }

    /// The roles of `accounts`, in their order, and why there are none of an
    /// account, for each that was not read.
    pub async fn list_roles(&self, accounts: &[PortalAccount]) -> (Vec<PortalRole>, Vec<String>) {
        let answers = join_all(accounts.iter().map(|account| self.roles_of(account))).await;
        let (mut roles, mut failures) = (Vec::new(), Vec::new());
        for answer in answers {
            match answer {
                Ok(found) => roles.extend(found),
                Err(error) => failures.push(error.to_string()),
            }
        }
        (roles, failures)
    }

    async fn roles_of(&self, account: &PortalAccount) -> Result<Vec<PortalRole>, StsError> {
        let request = (self.client.list_account_roles())
            .access_token(&*self.token)
            .account_id(&account.id);
        let answered = request.into_paginator().items().send();
        let found = (answered.collect::<Result<Vec<_>, _>>().await)
            .map_err(|error| failed(&format!("list the roles of {}", account.name), &error))?;
        let names = found.into_iter().filter_map(|role| role.role_name);
        let mut names: Vec<_> = names.filter(|name| is_role_name(name)).collect();
        names.sort();
        let role = |name| PortalRole {
            account: account.clone(),
            name,
        };
        Ok(names.into_iter().map(role).collect())
    }
}

fn is_account_id(id: &str) -> bool {
    id.len() == 12 && id.chars().all(|digit| digit.is_ascii_digit())
}

/// The characters IAM takes.
fn is_role_name(name: &str) -> bool {
    let is_part = |letter: char| letter.is_ascii_alphanumeric() || "_+=,.@-".contains(letter);
    !name.is_empty() && name.chars().all(is_part)
}

fn is_unauthorized(error: &SdkError<LogoutError>) -> bool {
    let answer = error.as_service_error();
    answer.is_some_and(LogoutError::is_unauthorized_exception)
}

fn failed<E>(what: &str, error: &SdkError<E>) -> StsError
where
    E: ProvideErrorMetadata + std::error::Error + 'static,
{
    let why = match error.message() {
        Some(message) => sanitize_text(message),
        None => causes(error),
    };
    StsError::SignInFailed(format!("IAM Identity Center did not {what}: {why}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::utils::test_env;
    use wiremock::{Mock, MockServer, ResponseTemplate, matchers::any};

    /// Another endpoint does not know the token, and says that it is over.
    #[tokio::test]
    #[serial_test::serial]
    async fn a_logout_goes_where_the_settings_of_its_profile_say() {
        let server = MockServer::start().await;
        let answer = ResponseTemplate::new(200);
        Mock::given(any()).respond_with(answer).mount(&server).await;
        let file = tempfile::NamedTempFile::new().unwrap();
        let settings = format!("[profile corp]\nendpoint_url = {}\n", server.uri());
        std::fs::write(&file, settings).unwrap();
        let before = std::env::var_os("AWS_CONFIG_FILE");
        test_env::set("AWS_CONFIG_FILE", file.path());
        let portal = SsoPortal {
            region: "eu-west-1".into(),
            ..SsoPortal::default()
        };
        let token = Zeroizing::new("token".into());
        let session = SsoAccounts::with_token(Some("corp"), &portal, token).await;
        test_env::set_or_remove("AWS_CONFIG_FILE", before);
        session.log_out().await.unwrap();
        let asked = server.received_requests().await.unwrap();
        let asked: Vec<_> = asked.iter().map(|request| request.url.path()).collect();
        assert_eq!(asked, ["/logout"]);
    }

    #[test]
    fn a_name_that_could_add_a_line_to_a_file_is_no_role() {
        for name in ["Reader", "AWS_Admin+Ops=a,b.c@d-e"] {
            assert!(is_role_name(name), "{name}");
        }
        for name in [
            "",
            "a b",
            "a\nrole_arn = x",
            "a]",
            "a#b",
            "a\u{1b}[2J",
            "ré",
        ] {
            assert!(!is_role_name(name), "{name:?}");
        }
        assert!(is_account_id("111122223333"));
        for id in ["", "11112222333", "11112222333a", "111122223333\n"] {
            assert!(!is_account_id(id), "{id:?}");
        }
    }
}
