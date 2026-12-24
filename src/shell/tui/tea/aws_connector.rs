//! What the dialog that connects AWS asks of the world: ~/.aws/config, read and added to, and the sign-in and the lists of IAM Identity Center. Nothing is written but the lines the last plan showed.

use anyhow::Result;
use futures_util::future::{BoxFuture, FutureExt};

use super::connect_aws::{ConnectAwsAnswer, ConnectAwsEffect, PlannedProfiles};
use crate::adapters::aws::sso_accounts::SsoAccounts;
use crate::adapters::aws::sso_cache::{move_login_file, read_login_file};
use crate::adapters::config::Config;
use crate::adapters::edited_file::WriteError;
use crate::adapters::profile::role_profiles::{RoleProfiles, find_portal, plan_role_profiles};
use crate::domain::types::SsoPortal;
use crate::domain::types::portal_role::{PortalAccount, PortalRole};
use crate::ports::StsError;
use crate::shell::cli::client_error::one_line;
use crate::shell::executor::ExecutorError;
use crate::shell::sso_login::{LoginOptions, ensure_sso_login};
use crate::shell::tui::failure::describe;

#[derive(Default)]
pub struct AwsConnector {
    /// What the dialog shows, until it is written or planned again, and the
    /// login it was planned with.
    planned: Option<(SsoPortal, RoleProfiles)>,
}

pub enum Ran {
    Answered(ConnectAwsAnswer),
    /// It takes IAM Identity Center a while.
    Asking(BoxFuture<'static, ConnectAwsAnswer>),
}

impl AwsConnector {
    pub fn run(&mut self, effect: ConnectAwsEffect, config: &Config) -> Ran {
        Ran::Answered(match effect {
            ConnectAwsEffect::ListAccounts(portal) => {
                return Ran::Asking(list_accounts(portal).boxed());
            }
            ConnectAwsEffect::ListRoles { portal, accounts } => {
                return Ran::Asking(list_roles(portal, accounts).boxed());
            }
            ConnectAwsEffect::FindPortal(start) => {
                ConnectAwsAnswer::Portal(find_portal(&start).map_err(|error| reason(&error)))
            }
            ConnectAwsEffect::PlanProfiles { portal, roles } => {
                let planned = self.plan(&portal, &roles, config);
                ConnectAwsAnswer::Planned(planned.map_err(|error| describe(&error)))
            }
            ConnectAwsEffect::SaveProfiles => {
                let saved = self.save();
                ConnectAwsAnswer::Saved(saved.map_err(|error| describe(&error.into())))
            }
        })
    }

    fn plan(
        &mut self,
        portal: &SsoPortal,
        roles: &[PortalRole],
        config: &Config,
    ) -> Result<PlannedProfiles> {
        // An `[auth.*]` named like an AWS profile makes config.toml invalid.
        let planned = plan_role_profiles(portal, roles, config.auth.keys().cloned())?;
        let shown = PlannedProfiles {
            path: planned.path().display().to_string(),
            sections: planned.sections.clone(),
            profile: planned.names.first().cloned().unwrap_or_default(),
        };
        self.planned = Some((portal.clone(), planned));
        Ok(shown)
    }

    fn save(&mut self) -> Result<(), WriteError> {
        let Some((signed_in, planned)) = self.planned.take() else {
            return Ok(());
        };
        planned.save()?;
        // One that stays behind is only asked for again.
        let _ = move_login_file(&signed_in, &planned.portal);
        Ok(())
    }
}

/// Why a question of the dialog has to be answered again.
pub fn reason(error: &anyhow::Error) -> String {
    one_line(&format!("{error:#}"))
}

/// Sign in to `portal`, for which there is no profile yet. The login the AWS
/// tools have under the name of its session may be one of another portal.
pub async fn sign_in(portal: &SsoPortal, force: bool) -> Result<()> {
    let is_another = read_login_file(portal).is_some_and(|login| {
        login.start_url.as_ref() != Some(&portal.start_url)
            || login.region.as_ref() != Some(&portal.region)
    });
    let options = LoginOptions {
        force: force || is_another,
        no_browser: false,
    };
    ensure_sso_login(None, portal, options).await?;
    Ok(())
}

async fn list_accounts(portal: SsoPortal) -> ConnectAwsAnswer {
    let listed = async { SsoAccounts::of_login(&portal).await?.list_accounts().await };
    let failure = |error: StsError| describe(&ExecutorError::from(error).into());
    ConnectAwsAnswer::Accounts(listed.await.map_err(failure))
}

async fn list_roles(portal: SsoPortal, accounts: Vec<PortalAccount>) -> ConnectAwsAnswer {
    let (roles, failures) = match SsoAccounts::of_login(&portal).await {
        Ok(portal) => portal.list_roles(&accounts).await,
        Err(error) => (Vec::new(), vec![error.to_string(); accounts.len()]),
    };
    ConnectAwsAnswer::Roles(roles, failures)
}
