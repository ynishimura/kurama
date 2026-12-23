//! The keys a client signs with, read once however often they are asked for: a person is asked for an MFA code only after they were read, and the request that sends the code signs with the same read.

use aws_credential_types::Credentials;
use aws_credential_types::provider::{self, ProvideCredentials, SharedCredentialsProvider, future};
use tokio::sync::OnceCell;

/// `provider`, asked until it answers and not again. 1Password and a
/// `credential_process` may each ask a person for every read. A client lives
/// for one AssumeRole, so the keys do not outlive their time here.
#[derive(Debug)]
pub(super) struct ReadOnce {
    provider: SharedCredentialsProvider,
    keys: OnceCell<Credentials>,
}

impl ReadOnce {
    pub(super) fn new(provider: SharedCredentialsProvider) -> Self {
        Self {
            provider,
            keys: OnceCell::new(),
        }
    }

    async fn read(&self) -> provider::Result {
        self.keys
            .get_or_try_init(|| self.provider.provide_credentials())
            .await
            .cloned()
    }
}

impl ProvideCredentials for ReadOnce {
    fn provide_credentials<'a>(&'a self) -> future::ProvideCredentials<'a>
    where
        Self: 'a,
    {
        future::ProvideCredentials::new(self.read())
    }
}
