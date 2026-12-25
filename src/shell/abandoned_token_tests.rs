//! What becomes of a token once nobody waits for it any more: the run was
//! stopped, or the person left the screen.

use super::*;
use crate::adapters::closing::wait_for_closings;
use crate::adapters::config::AuthToml;
use crate::domain::types::{AuthSource, SecretRef, TimeDelta};
use crate::ports::SecretError;
use crate::ports::aws_credentials::MockAwsProfileCredentials;
use crate::ports::secret::MockSecretResolver;
use crate::ports::token_store::TokenStoreError;
use async_trait::async_trait;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::Notify;

pub(super) const PUBLIC_CLIENT: &str = "kind = \"oauth\"\ngrant_type = \"device_code\"\ndevice_auth_url = \"https://as.example.com/device\"\ntoken_url = \"https://as.example.com/token\"\nclient_id = \"id\"\n";

pub(super) fn client(toml: &str) -> OAuthClientConfig {
    match toml::from_str::<AuthToml>(toml).unwrap().typed("abandoned") {
        Ok(AuthSource::OAuth(client)) => client,
        other => panic!("expected an oauth source, got {other:?}"),
    }
}

/// An authorization server that answers when it is let.
#[derive(Clone, Default)]
pub(super) struct Server {
    requests: Arc<Mutex<Vec<String>>>,
    pub(super) asked: Arc<Notify>,
    pub(super) let_answer: Arc<Notify>,
    pub(super) refuses: bool,
}

#[async_trait]
impl HttpClient for Server {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        let asks_for_a_code = request.url.ends_with("/device");
        self.requests.lock().unwrap().push(request.url);
        self.asked.notify_one();
        self.let_answer.notified().await;
        let (status, body) = match self.refuses {
            _ if asks_for_a_code => (
                200,
                r#"{"device_code":"dc","user_code":"AB-CD","verification_uri":"https://as.example.com/enter","expires_in":300}"#,
            ),
            true => (400, r#"{"error":"invalid_grant"}"#),
            false => (
                200,
                r#"{"access_token":"new","expires_in":3600,"refresh_token":"rt-2"}"#,
            ),
        };
        Ok(HttpResponse {
            status,
            headers: vec![],
            body: body.into(),
        })
    }
}

#[derive(Clone)]
pub(super) struct Store(Arc<Mutex<Option<OAuthToken>>>);

impl Store {
    pub(super) fn expired(client: &OAuthClientConfig) -> Self {
        Self::expiring_in(-60, client)
    }

    /// With the token `old`, whose refresh token is `rt-1`.
    pub(super) fn expiring_in(seconds: i64, client: &OAuthClientConfig) -> Self {
        let mut token = OAuthToken::bearer("old");
        token.binding = Some(client.binding());
        token.refresh_token = Some("rt-1".into());
        token.expires_at = Some(crate::adapters::clock::now() + TimeDelta::seconds(seconds));
        Self(Arc::new(Mutex::new(Some(token))))
    }

    fn refresh_token(&self) -> Option<String> {
        let token = self.0.lock().unwrap();
        token.as_ref().and_then(|token| token.refresh_token.clone())
    }
}

#[async_trait]
impl TokenStore for Store {
    async fn load(&self, _: &str) -> Result<Option<OAuthToken>, TokenStoreError> {
        Ok(self.0.lock().unwrap().clone())
    }
    async fn store(&self, _: &str, token: &OAuthToken) -> Result<(), TokenStoreError> {
        *self.0.lock().unwrap() = Some(token.clone());
        Ok(())
    }
    async fn remove(&self, _: &str) -> Result<(), TokenStoreError> {
        *self.0.lock().unwrap() = None;
        Ok(())
    }
}

/// Ask for a token and leave once `asked`; then the server may answer.
async fn leave_once(
    asked: &Notify,
    client: &OAuthClientConfig,
    server: &Server,
    store: &Store,
    secrets: impl SecretResolver + 'static,
) {
    let runtime = ApiRuntime::test(
        Config::default(),
        server.clone(),
        store.clone(),
        secrets,
        MockAwsProfileCredentials::new(),
        true,
    );
    tokio::select! {
        _ = runtime.ensure_token(client, TokenMode::Reuse) => panic!("nothing has answered yet"),
        () = asked.notified() => {}
    }
    server.let_answer.notify_one();
    wait_for_closings(Duration::from_secs(20)).await;
}

#[tokio::test]
#[serial_test::serial]
async fn the_answer_of_a_sent_refresh_is_stored() {
    let client = client(PUBLIC_CLIENT);
    let (server, store) = (Server::default(), Store::expired(&client));
    leave_once(
        &server.asked,
        &client,
        &server,
        &store,
        MockSecretResolver::new(),
    )
    .await;
    assert_eq!(store.refresh_token().as_deref(), Some("rt-2"));
}

#[tokio::test]
#[serial_test::serial]
async fn a_refused_refresh_starts_no_login() {
    let client = client(PUBLIC_CLIENT);
    let store = Store::expired(&client);
    let server = Server {
        refuses: true,
        ..Server::default()
    };
    leave_once(
        &server.asked,
        &client,
        &server,
        &store,
        MockSecretResolver::new(),
    )
    .await;
    let requests = server.requests.lock().unwrap().clone();
    assert_eq!(requests, ["https://as.example.com/token"]);
}

/// 1Password that waits for a person, as a process that has to be ended.
struct Prompt {
    asked: Arc<Notify>,
    ended: Arc<AtomicBool>,
}

struct Process(Arc<AtomicBool>);

impl Drop for Process {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[async_trait]
impl SecretResolver for Prompt {
    async fn resolve(&self, _: &SecretRef) -> Result<Secret, SecretError> {
        let _op = Process(Arc::clone(&self.ended));
        self.asked.notify_one();
        std::future::pending().await
    }
}

#[tokio::test]
#[serial_test::serial]
async fn the_wait_for_a_secret_ends_and_sends_nothing() {
    let client = client(&format!(
        "{PUBLIC_CLIENT}client_secret = \"op://Agent/Item/secret\"\n"
    ));
    let (server, store) = (Server::default(), Store::expired(&client));
    let (asked, ended) = (Arc::new(Notify::new()), Arc::new(AtomicBool::new(false)));
    let prompt = Prompt {
        asked: Arc::clone(&asked),
        ended: Arc::clone(&ended),
    };
    leave_once(&asked, &client, &server, &store, prompt).await;
    assert!(ended.load(Ordering::SeqCst), "`op` was left waiting");
    assert!(server.requests.lock().unwrap().is_empty());
    assert_eq!(store.refresh_token().as_deref(), Some("rt-1"));
}
