//! Adds a profile for a role of IAM Identity Center to `~/.aws/config`, with the settings `aws configure sso` writes. What the file has already stays byte for byte: sections are only put after it.

use std::collections::HashSet;
use std::path::Path;

use anyhow::Result;

use super::load_profiles;
use super::loader::AwsConfigLoader;
use super::parser::{find_sso_profile, parse_sso_sessions};
use crate::adapters::edited_file::{EditedFile, WriteError, separator};
use crate::domain::functions::start_url::{StartUrl, parse_start_url};
use crate::domain::types::portal_role::{PortalRole, untaken_name};
use crate::domain::types::{SsoPortal, SsoRole};

/// The file that was read, and what a save puts after it.
pub struct RoleProfiles {
    file: EditedFile,
    /// Empty where the file has a profile for every role.
    pub sections: String,
    /// The profile of each role: a new one, or the one that is there.
    pub names: Vec<String>,
}

/// Where the login for `start` comes from: the `[sso-session]` the file has for
/// it, or a new one. `None` where neither says the region.
pub fn find_portal(start: &StartUrl) -> Result<Option<SsoPortal>> {
    Ok(portal_in(open_aws_config()?.content(), start))
}

/// The profiles for `roles`, under names that neither an AWS profile nor one of
/// `others` has.
pub fn plan_role_profiles(
    portal: &SsoPortal,
    roles: &[PortalRole],
    others: impl IntoIterator<Item = String>,
) -> Result<RoleProfiles> {
    let profiles = load_profiles()?;
    let names = profiles.iter().map(|profile| profile.name().to_owned());
    let taken = names.chain(others).collect();
    Ok(plan_in(open_aws_config()?, portal, roles, taken))
}

impl RoleProfiles {
    pub fn path(&self) -> &Path {
        self.file.path()
    }

    pub fn save(&self) -> Result<(), WriteError> {
        let content = self.file.content();
        let separator = separator(content);
        self.file
            .save(&format!("{content}{separator}{}", self.sections))
    }
}

fn open_aws_config() -> Result<EditedFile> {
    let path = AwsConfigLoader::new()?.resolve_config_path();
    Ok(EditedFile::read(path)?)
}

fn portal_in(config: &str, start: &StartUrl) -> Option<SsoPortal> {
    let sessions = parse_sso_sessions(config);
    let is_it = |known: &&SsoPortal| {
        parse_start_url(&known.start_url).is_ok_and(|known| known.url == start.url)
            && (start.region.as_ref()).is_none_or(|region| *region == known.region)
    };
    if let Some(known) = sessions.iter().find(is_it) {
        return Some(known.clone());
    }
    let is_taken = |name: &str| {
        let mut names = sessions.iter().map(|known| known.session.as_deref());
        names.any(|known| known == Some(name))
    };
    Some(SsoPortal {
        start_url: start.url.clone(),
        region: start.region.clone()?,
        session: Some(untaken_name(&start.name, is_taken)),
        scopes: vec![SsoPortal::ACCOUNT_ACCESS.into()],
    })
}

fn plan_in(
    file: EditedFile,
    portal: &SsoPortal,
    roles: &[PortalRole],
    mut taken: HashSet<String>,
) -> RoleProfiles {
    let config = file.content();
    let session = portal.session.as_deref().unwrap_or_default();
    let SsoPortal {
        start_url, region, ..
    } = portal;
    let (mut names, mut sections) = (Vec::new(), Vec::new());
    for role in roles {
        let (account, role_name) = (&role.account.id, &role.name);
        let sso = SsoRole {
            account_id: Some(account.clone()),
            role_name: Some(role_name.clone()),
        };
        let name = find_sso_profile(config, session, &sso).unwrap_or_else(|| {
            let name = untaken_name(&role.profile_name(), |name| taken.contains(name));
            sections.push(format!(
                "[profile {name}]\n\
                 sso_session = {session}\n\
                 sso_account_id = {account}\n\
                 sso_role_name = {role_name}\n\
                 region = {region}\n"
            ));
            taken.insert(name.clone());
            name
        });
        names.push(name);
    }
    let is_there = parse_sso_sessions(config).contains(portal);
    if !sections.is_empty() && !is_there {
        let session = format!(
            "[sso-session {session}]\n\
             sso_start_url = {start_url}\n\
             sso_region = {region}\n\
             sso_registration_scopes = {}\n",
            portal.scopes.join(",")
        );
        sections.insert(0, session);
    }
    let sections = sections.join("\n");
    RoleProfiles {
        file,
        sections,
        names,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::portal_role::PortalAccount;
    use std::path::PathBuf;

    const THERE: &str = "\
# my roles
[default]
region = us-east-1

[sso-session acme]
sso_start_url = https://corp.awsapps.com/start#/
sso_region = eu-west-1

[profile old]   ; keep
sso_session = acme
sso_account_id = 111122223333
sso_role_name = Reader";

    fn start(text: &str, region: Option<&str>) -> StartUrl {
        StartUrl {
            region: region.map(str::to_owned),
            ..parse_start_url(text).unwrap()
        }
    }

    fn role(id: &str, account: &str, name: &str) -> PortalRole {
        PortalRole {
            account: PortalAccount {
                id: id.into(),
                name: account.into(),
            },
            name: name.into(),
        }
    }

    fn plan(content: &str, portal: &SsoPortal, roles: &[PortalRole]) -> RoleProfiles {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config");
        std::fs::write(&path, content).unwrap();
        let taken = HashSet::from(["prod-reader".to_owned()]);
        plan_in(EditedFile::read(path).unwrap(), portal, roles, taken)
    }

    #[test]
    fn the_session_of_the_start_url_is_used_again() {
        let find = |start_url, region| portal_in(THERE, &start(start_url, region));
        let known = SsoPortal {
            start_url: "https://corp.awsapps.com/start#/".into(),
            region: "eu-west-1".into(),
            session: Some("acme".into()),
            scopes: vec![],
        };
        assert_eq!(find("corp.awsapps.com", None), Some(known.clone()));
        assert_eq!(find("corp.awsapps.com", Some("eu-west-1")), Some(known));

        // Another region is another login, and one of another company gets a
        // name of its own.
        let session = |start_url, region| find(start_url, region).unwrap().session.unwrap();
        assert_eq!(session("corp.awsapps.com", Some("us-east-1")), "corp");
        assert_eq!(session("acme.awsapps.com", Some("us-east-1")), "acme-2");
        assert_eq!(find("other.awsapps.com", None), None);
    }

    #[test]
    fn a_new_file_has_the_session_and_a_profile_for_each_role() {
        let portal = portal_in("", &start("corp.awsapps.com", Some("eu-west-1"))).unwrap();
        let roles = [
            role("111122223333", "prod", "Reader"),
            role("444455556666", "Prod", "reader"),
        ];
        let planned = plan("", &portal, &roles);
        assert_eq!(planned.names, ["prod-reader-2", "prod-reader-3"]);
        let expected = "\
[sso-session corp]
sso_start_url = https://corp.awsapps.com/start
sso_region = eu-west-1
sso_registration_scopes = sso:account:access

[profile prod-reader-2]
sso_session = corp
sso_account_id = 111122223333
sso_role_name = Reader
region = eu-west-1

[profile prod-reader-3]
sso_session = corp
sso_account_id = 444455556666
sso_role_name = reader
region = eu-west-1
";
        assert_eq!(planned.sections, expected);
    }

    #[test]
    fn what_is_there_is_not_written_again() {
        let portal = portal_in(THERE, &start("corp.awsapps.com", None)).unwrap();
        let known = role("111122223333", "prod", "Reader");
        let planned = plan(THERE, &portal, std::slice::from_ref(&known));
        assert_eq!(
            (planned.names, planned.sections),
            (vec!["old".into()], String::new())
        );

        let planned = plan(THERE, &portal, &[known, role("1", "prod", "Admin")]);
        assert_eq!(planned.names, ["old", "prod-admin"]);
        assert!(
            planned
                .sections
                .starts_with("[profile prod-admin]\nsso_session = acme\n")
        );
    }

    #[test]
    fn a_save_puts_the_sections_after_the_bytes_of_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path: PathBuf = dir.path().join("config");
        std::fs::write(&path, THERE).unwrap();
        let portal = portal_in(THERE, &start("corp.awsapps.com", None)).unwrap();
        let file = EditedFile::read(path.clone()).unwrap();
        let roles = [role("1", "prod", "Admin")];
        let planned = plan_in(file, &portal, &roles, HashSet::new());
        planned.save().unwrap();
        let written = std::fs::read_to_string(&path).unwrap();
        assert_eq!(written, format!("{THERE}\n\n{}", planned.sections));
        // Read again, the file is not the one that was planned with.
        assert!(matches!(planned.save(), Err(WriteError::Changed { .. })));
    }
}
