//! Adds a profile for a role of IAM Identity Center to `~/.aws/config`, with the settings `aws configure sso` writes. What the file has already stays byte for byte: sections are only put after it, under names nothing in the AWS files has, and only where the new text reads back as what was planned.

use std::collections::HashSet;
use std::path::Path;

use anyhow::Result;

use super::loader::AwsConfigLoader;
use super::parser::{
    find_sso_profile, parse_aws_profiles, parse_sso_sessions, section_names, sso_session_names,
};
use crate::adapters::edited_file::{EditedFile, WriteError, separator};
use crate::adapters::error::CoreError;
use crate::domain::Profile;
use crate::domain::functions::start_url::{StartUrl, parse_start_url};
use crate::domain::types::portal_role::{PortalRole, untaken_name};
use crate::domain::types::{SsoPortal, SsoRole};

/// The file that was read, and what a save puts after it.
#[derive(Debug)]
pub struct RoleProfiles {
    file: EditedFile,
    /// All of the file after the save.
    text: String,
    /// Empty where the file has a profile for every role.
    pub sections: String,
    /// The profile of each role: a new one, or the one that is there.
    pub names: Vec<String>,
    /// Where they get their login. Its session may be called otherwise than
    /// when the person signed in.
    pub portal: SsoPortal,
}

/// Where the login for `start` comes from: the `[sso-session]` the file has for
/// it, or a new one. `None` where neither says the region.
pub fn find_portal(start: &StartUrl) -> Result<Option<SsoPortal>> {
    let file = EditedFile::read(AwsConfigLoader::new()?.resolve_config_path())?;
    let config = file.content();
    let new = |region: &String| new_portal(config, start, region);
    Ok(known_portal(config, start).or_else(|| start.region.as_ref().map(new)))
}

/// The profiles for `roles`, for the files as they are now: signing in and
/// choosing take a while. No name is given that the files or `others` have.
pub fn plan_role_profiles(
    signed_in: &SsoPortal,
    roles: &[PortalRole],
    others: impl IntoIterator<Item = String>,
) -> Result<RoleProfiles> {
    let loader = AwsConfigLoader::new()?;
    let file = EditedFile::read(loader.resolve_config_path())?;
    // One that cannot be read may have any name.
    let credentials = (loader.read_credentials_file()).map_err(|why| WriteError::Refused {
        path: file.path().to_owned(),
        why: why.to_string(),
    })?;
    plan_in(file, &credentials, signed_in, roles, others)
}

impl RoleProfiles {
    pub fn path(&self) -> &Path {
        self.file.path()
    }

    pub fn save(&self) -> Result<(), WriteError> {
        self.file.save(&self.text)
    }
}

fn known_portal(config: &str, start: &StartUrl) -> Option<SsoPortal> {
    let is_it = |known: &SsoPortal| {
        parse_start_url(&known.start_url).is_ok_and(|known| known.url == start.url)
            && (start.region.as_ref()).is_none_or(|region| *region == known.region)
    };
    parse_sso_sessions(config).into_iter().find(is_it)
}

fn new_portal(config: &str, start: &StartUrl, region: &str) -> SsoPortal {
    let taken = sso_session_names(config);
    SsoPortal {
        start_url: start.url.clone(),
        region: region.to_owned(),
        session: Some(untaken_name(&start.name, |name| taken.contains(name))),
        scopes: vec![SsoPortal::ACCOUNT_ACCESS.into()],
    }
}

fn plan_in(
    file: EditedFile,
    credentials: &str,
    signed_in: &SsoPortal,
    roles: &[PortalRole],
    others: impl IntoIterator<Item = String>,
) -> Result<RoleProfiles> {
    let config = file.content();
    let start = StartUrl {
        region: Some(signed_in.region.clone()),
        ..parse_start_url(&signed_in.start_url).map_err(CoreError::config)?
    };
    let known = known_portal(config, &start);
    let portal = (known.clone()).unwrap_or_else(|| new_portal(config, &start, &signed_in.region));
    let session = portal.session.as_deref().unwrap_or_default();

    // Where the person works, which is not where the company signs in.
    let default = parse_aws_profiles(config, credentials).remove("default");
    let region = (default.as_ref().and_then(Profile::region_raw))
        .filter(|region| !region.is_empty())
        .unwrap_or(&portal.region);

    let there = [config, credentials].map(section_names).concat();
    let mut taken: HashSet<_> = there.into_iter().map(|(_, name)| name).collect();
    taken.extend(others);
    // Every tool uses that one where no profile is named.
    taken.insert("default".into());

    let (mut names, mut sections) = (Vec::new(), Vec::new());
    for role in roles {
        let (account, role_name) = (&role.account.id, &role.name);
        let name = find_sso_profile(config, session, &sso_role(role)).unwrap_or_else(|| {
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
    if !sections.is_empty() && known.is_none() {
        let SsoPortal {
            start_url, region, ..
        } = &portal;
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
    let text = format!("{config}{}{sections}", separator(config));
    if !sections.is_empty()
        && let Err(why) = check_outcome(&text, &portal, roles.iter().zip(&names))
    {
        let path = file.path().to_owned();
        return Err(WriteError::Refused { path, why }.into());
    }
    Ok(RoleProfiles {
        file,
        text,
        sections,
        names,
        portal,
    })
}

/// Whether the AWS tools take `text`, and it says what was planned. `Err` says
/// what is wrong with it.
fn check_outcome<'a>(
    text: &str,
    portal: &SsoPortal,
    planned: impl IntoIterator<Item = (&'a PortalRole, &'a String)>,
) -> Result<(), String> {
    let mut seen = HashSet::new();
    let mut sections = section_names(text).into_iter();
    if let Some((kind, name)) = sections.find(|section| !seen.insert(section.clone())) {
        let section = format!("{kind} {name}");
        return Err(format!(
            "it has [{}] twice, and the AWS tools want each section once",
            section.trim_start()
        ));
    }
    let session = portal.session.as_deref().unwrap_or_default();
    let is_there = |(role, name): (&PortalRole, &String)| {
        find_sso_profile(text, session, &sso_role(role)).as_ref() == Some(name)
    };
    if parse_sso_sessions(text).contains(portal) && planned.into_iter().all(is_there) {
        Ok(())
    } else {
        Err("read again, it would not have the new profiles".into())
    }
}

fn sso_role(role: &PortalRole) -> SsoRole {
    SsoRole {
        account_id: Some(role.account.id.clone()),
        role_name: Some(role.name.clone()),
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

    fn portal(session: &str, region: &str) -> SsoPortal {
        SsoPortal {
            start_url: "https://corp.awsapps.com/start".into(),
            region: region.into(),
            session: Some(session.into()),
            scopes: vec![SsoPortal::ACCOUNT_ACCESS.into()],
        }
    }

    fn try_plan(config: &str, credentials: &str, roles: &[PortalRole]) -> Result<RoleProfiles> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config");
        std::fs::write(&path, config).unwrap();
        let file = EditedFile::read(path).unwrap();
        let others = ["prod-reader".to_owned()];
        plan_in(
            file,
            credentials,
            &portal("corp", "eu-west-1"),
            roles,
            others,
        )
    }

    fn plan(config: &str, roles: &[PortalRole]) -> RoleProfiles {
        try_plan(config, "", roles).unwrap()
    }

    #[test]
    fn the_session_of_the_start_url_is_used_again() {
        let known = |region| known_portal(THERE, &start("corp.awsapps.com", region));
        let acme = SsoPortal {
            start_url: "https://corp.awsapps.com/start#/".into(),
            scopes: vec![],
            ..portal("acme", "eu-west-1")
        };
        assert_eq!(known(None), Some(acme.clone()));
        assert_eq!(known(Some("eu-west-1")), Some(acme));
        // Another region is another login.
        assert_eq!(known(Some("us-east-1")), None);
        let other = start("other.awsapps.com", None);
        assert_eq!(known_portal(THERE, &other), None);
    }

    #[test]
    fn a_new_file_has_the_session_and_a_profile_for_each_role() {
        let roles = [
            role("111122223333", "prod", "Reader"),
            role("444455556666", "Prod", "reader"),
        ];
        let planned = plan("", &roles);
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
        let known = role("111122223333", "prod", "Reader");
        let planned = plan(THERE, std::slice::from_ref(&known));
        assert_eq!(
            (planned.names, planned.sections),
            (vec!["old".into()], String::new())
        );

        let planned = plan(THERE, &[known, role("1", "prod", "Admin")]);
        assert_eq!(planned.names, ["old", "prod-admin"]);
        // The region is the one of `[default]`.
        let added = "[profile prod-admin]\nsso_session = acme\nsso_account_id = 1\n\
                     sso_role_name = Admin\nregion = us-east-1\n";
        assert_eq!(planned.sections, added);

        // `[default]` may name none.
        let empty = THERE.replace("us-east-1", "");
        let planned = plan(&empty, &[role("1", "prod", "Admin")]);
        assert!(planned.sections.ends_with("region = eu-west-1\n"));

        // The AWS SDK refuses a session beside settings of its own.
        let broken = format!("{THERE}\nsso_region = eu-west-1\n");
        let planned = plan(&broken, &[role("111122223333", "prod", "Reader")]);
        assert_eq!(planned.names, ["prod-reader-2"]);
    }

    /// Two sections of one name, and no `aws` command reads the file.
    #[test]
    fn a_session_never_gets_a_name_that_is_in_the_file() {
        let url = "sso_start_url = https://corp.awsapps.com/start\n";
        let other = "sso_start_url = https://other.awsapps.com/start\nsso_region = eu-west-1\n";
        for there in [
            format!("[sso-session corp]\n{url}"),
            format!("[sso-session corp]\n{other}"),
            format!("[sso-session \"corp\"]\n{other}"),
            format!("[ sso-session   'corp' ]\n{other}"),
            format!("[sso-session corp] live\n{other}"),
            // Its session is gone: it gets none that is not its own.
            "[profile prod-admin]\nsso_session = corp\nsso_account_id = 1\n\
             sso_role_name = Admin\n"
                .into(),
        ] {
            let planned = plan(&there, &[role("1", "prod", "Admin")]);
            assert_eq!(planned.portal, portal("corp-2", "eu-west-1"), "{there}");
            assert!(planned.sections.starts_with("[sso-session corp-2]\n"));
            let named = planned.names[0].starts_with("prod-admin");
            assert!(named && !there.contains(&format!("[profile {}]", planned.names[0])));
        }
        // Written while the browser was open: the login that was made is used
        // with it.
        let there = format!("[sso-session work]\n{url}sso_region = eu-west-1\n");
        let planned = plan(&there, &[role("1", "prod", "Admin")]);
        assert_eq!(planned.portal.session.as_deref(), Some("work"));
        assert!(!planned.sections.contains("[sso-session"));
    }

    #[test]
    fn a_profile_never_gets_a_name_the_aws_files_have() {
        let config = "[profile  \"prod-admin\" ]\nregion = x\n[profile prod-admin-2] live\n";
        let credentials = "[prod-admin-3]\n";
        let admin = role("1", "prod", "Admin");
        let planned = try_plan(config, credentials, &[admin]).unwrap();
        assert_eq!(planned.names, ["prod-admin-4"]);
        // Every command without a profile would use it.
        let planned = plan("", &[role("1", "Default", "_")]);
        assert_eq!(planned.names, ["default-2"]);
    }

    #[test]
    fn a_text_that_does_not_say_what_was_planned_is_not_written() {
        let refusal = |config: &str, role: PortalRole| {
            let error = try_plan(config, "", &[role]).unwrap_err();
            error.downcast_ref::<WriteError>().unwrap().to_string()
        };
        let twice = format!("{THERE}\n[profile old]\n");
        let why = refusal(&twice, role("1", "prod", "Admin"));
        assert!(why.contains("nothing was written"), "{why}");
        assert!(why.contains("[profile old] twice"), "{why}");
        // What the portal answers is checked before it comes here.
        let why = refusal("", role("1", "prod", "Reader\ncredential_process = x"));
        assert!(why.contains("would not have the new profiles"), "{why}");
    }

    #[test]
    #[serial_test::serial]
    fn a_credentials_file_that_cannot_be_read_stops_the_plan() {
        use crate::adapters::utils::test_env;
        let dir = tempfile::tempdir().unwrap();
        let names = ["AWS_CONFIG_FILE", "AWS_SHARED_CREDENTIALS_FILE"];
        let before = names.map(std::env::var_os);
        test_env::set(names[0], dir.path().join("config"));
        test_env::set(names[1], dir.path());
        let planned = plan_role_profiles(&portal("corp", "eu-west-1"), &[], []);
        for (name, before) in names.iter().zip(&before) {
            test_env::set_or_remove(name, before.as_ref());
        }
        let error = planned.unwrap_err();
        assert!(error.is::<WriteError>());
        let why = format!("{} cannot be read", dir.path().display());
        assert!(error.to_string().contains(&why), "{error}");
    }

    #[test]
    fn a_save_puts_the_sections_after_the_bytes_of_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path: PathBuf = dir.path().join("config");
        std::fs::write(&path, THERE).unwrap();
        let file = EditedFile::read(path.clone()).unwrap();
        let roles = [role("1", "prod", "Admin")];
        let planned = plan_in(file, "", &portal("acme", "eu-west-1"), &roles, []).unwrap();
        planned.save().unwrap();
        let written = std::fs::read_to_string(&path).unwrap();
        assert_eq!(written, format!("{THERE}\n\n{}", planned.sections));
        // Read again, the file is not the one that was planned with.
        assert!(matches!(planned.save(), Err(WriteError::Changed { .. })));
    }
}
