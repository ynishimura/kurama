//! What a reference to a secret looks like: one example for each store this
//! machine can read, for whoever is asked where a secret is kept.

use crate::domain::types::{AwsSecretStore, SecretRef};

/// The stores this machine can read, found without asking any of them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SecretStores<'a> {
    /// The vault to name, when the 1Password CLI is installed.
    pub vault: Option<&'a str>,
    /// An AWS profile to read AWS Secrets Manager and Parameter Store as.
    pub aws_profile: Option<&'a str>,
}

/// References to `field` of `item`, one for each scheme `stores` can read.
pub fn example_references(item: &str, field: &str, stores: SecretStores) -> Vec<String> {
    let place = |scheme: &str| {
        let is_aws = [
            AwsSecretStore::SecretsManager,
            AwsSecretStore::ParameterStore,
        ]
        .iter()
        .any(|store| store.scheme() == scheme);
        if is_aws {
            stores.aws_profile
        } else {
            stores.vault
        }
    };
    SecretRef::schemes()
        .filter_map(|scheme| Some(format!("{scheme}://{}/{item}/{field}", place(scheme)?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_store_that_is_here_has_an_example_that_is_a_reference() {
        let examples = |vault, aws_profile| {
            let stores = SecretStores { vault, aws_profile };
            example_references("kurama-github", "credential", stores)
        };
        assert_eq!(
            examples(Some("Agent"), Some("dev")),
            [
                "op://Agent/kurama-github/credential",
                "aws-secrets://dev/kurama-github/credential",
                "aws-ssm://dev/kurama-github/credential",
            ]
        );
        for example in examples(Some("Agent"), Some("dev")) {
            assert!(SecretRef::parse(&example).unwrap().is_reference());
        }
        assert_eq!(
            examples(Some("<vault>"), None),
            ["op://<vault>/kurama-github/credential"]
        );
        assert_eq!(examples(None, Some("dev")).len(), 2);
        assert!(examples(None, None).is_empty());
    }
}
