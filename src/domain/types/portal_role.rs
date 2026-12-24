//! A role that IAM Identity Center lets a person use, and the name its AWS profile gets. The names in it come from the company's portal: they are data, and no part of them but letters and digits goes into a profile's name.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortalAccount {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortalRole {
    pub account: PortalAccount,
    pub name: String,
}

impl PortalRole {
    /// `<account>-<role>`, in lowercase letters, digits and dashes. An account
    /// whose name does not come through that goes by its number.
    pub fn profile_name(&self) -> String {
        let PortalAccount { id, name } = &self.account;
        let account = if name.is_ascii() && !dashed(name).is_empty() {
            name
        } else {
            id
        };
        dashed(&format!("{account}-{}", self.name))
    }
}

/// `text` in lowercase letters, digits and single dashes between them.
fn dashed(text: &str) -> String {
    let words = text.split(|letter: char| !letter.is_ascii_alphanumeric());
    let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
    words.join("-").to_ascii_lowercase()
}

/// `name`, or the first of `name-2`, `name-3`, … that is not `taken`.
pub fn untaken_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let numbered = (2..).map(|number| format!("{name}-{number}"));
    std::iter::once(name.to_owned())
        .chain(numbered)
        .find(|name| !taken(name))
        .expect("the numbers do not end")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_is_named_after_the_account_and_the_role() {
        for (account, role, name) in [
            ("prod", "Reader", "prod-reader"),
            (
                "Acme Prod (EU)",
                "AWS_Admin+Ops",
                "acme-prod-eu-aws-admin-ops",
            ),
            ("本番", "Reader", "111122223333-reader"),
            ("café", "Reader", "111122223333-reader"),
            ("--", "Reader", "111122223333-reader"),
            ("x]\n[profile default", "Reader", "x-profile-default-reader"),
        ] {
            let role = PortalRole {
                account: PortalAccount {
                    id: "111122223333".into(),
                    name: account.into(),
                },
                name: role.into(),
            };
            assert_eq!(role.profile_name(), name, "{account}");
        }
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let taken = ["prod", "prod-2"];
        let untaken = |name: &str| untaken_name(name, |name| taken.contains(&name));
        assert_eq!(untaken("dev"), "dev");
        assert_eq!(untaken("prod"), "prod-3");
    }
}
