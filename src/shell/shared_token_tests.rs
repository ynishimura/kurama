//! What a run does while another one holds the lock of its source.

use super::abandoned_token_tests::{PUBLIC_CLIENT, Server, Store, client};
use super::*;
use crate::ports::aws_credentials::MockAwsProfileCredentials;
use crate::ports::secret::MockSecretResolver;

const SERVICE: &str = "kind = \"oauth\"\ngrant_type = \"client_credentials\"\ntoken_url = \"https://as.example.com/token\"\nclient_id = \"id\"\n";

struct Runs {
    client: OAuthClientConfig,
    server: Server,
    runtime: ApiRuntime,
    _locks: tempfile::TempDir,
}

impl Runs {
    /// With `old` in the store, good for an hour more.
    fn new(source: &str) -> Self {
        let client = client(source);
        let server = Server::default();
        let locks = tempfile::tempdir().unwrap();
        let mut runtime = ApiRuntime::test(
            Config::default(),
            server.clone(),
            Store::expiring_in(3600, &client),
            MockSecretResolver::new(),
            MockAwsProfileCredentials::new(),
            true,
        );
        runtime.locks_dir = locks.path().to_path_buf();
        Self {
            client,
            server,
            runtime,
            _locks: locks,
        }
    }

    /// A run that has asked the server and waits for its answer.
    async fn start(&self, mode: TokenMode) -> tokio::task::JoinHandle<Result<TokenOutput>> {
        let (runtime, client) = (self.runtime.clone(), self.client.clone());
        let run = tokio::spawn(async move { runtime.ensure_token(&client, mode).await });
        self.server.asked.notified().await;
        run
    }

    /// Until the run beside this one waits for a person.
    async fn wait_for_open_login(&self) {
        let is_open = || ProfileLock::is_login_open(&self.runtime.locks_dir, &self.client.name);
        let open = async {
            while !is_open() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let open = tokio::time::timeout(Duration::from_secs(5), open).await;
        open.expect("no run waits for a person");
    }
}

fn replace(rejected: &str) -> TokenMode {
    TokenMode::Replace {
        rejected: rejected.into(),
    }
}

/// The new token ends the stored one, however good that looks.
#[rstest::rstest]
#[case::a_refresh(PUBLIC_CLIENT, replace("old"))]
#[case::a_login_without_a_person(SERVICE, TokenMode::ForceGrant)]
#[tokio::test]
#[serial_test::serial]
async fn a_run_waits_for_the_new_token_of_another(#[case] source: &str, #[case] mode: TokenMode) {
    let runs = Runs::new(source);
    let holder = runs.start(mode).await;
    let (output, ()) = tokio::join!(
        runs.runtime.ensure_token(&runs.client, TokenMode::Reuse),
        async { runs.server.let_answer.notify_one() }
    );
    assert_eq!(output.unwrap().token.access_token, "new");
    holder.await.unwrap().unwrap();
}

/// Its person can take minutes, and the stored token stays good till then.
#[rstest::rstest]
#[case::any_token(TokenMode::Reuse)]
#[case::another_than_the_rejected_one(replace("older"))]
#[tokio::test]
#[serial_test::serial]
async fn a_good_token_is_used_beside_an_open_login(#[case] mode: TokenMode) {
    let runs = Runs::new(PUBLIC_CLIENT);
    let login = runs.start(TokenMode::ForceGrant).await;
    runs.server.let_answer.notify_one();
    runs.wait_for_open_login().await;
    let output = tokio::time::timeout(
        Duration::from_secs(5),
        runs.runtime.ensure_token(&runs.client, mode),
    )
    .await
    .expect("the run waited for the login")
    .unwrap();
    assert!(output.reused);
    assert_eq!(output.token.access_token, "old");
    login.abort();
}

/// Not only `login --force`: the stored token is over, and so is its refresh.
#[tokio::test]
#[serial_test::serial]
async fn a_run_that_starts_to_wait_for_a_person_says_so() {
    let mut runs = Runs::new(PUBLIC_CLIENT);
    runs.server.refuses = true;
    runs.runtime.set_token_http(Arc::new(runs.server.clone()));
    runs.runtime.token_store = Arc::new(Store::expired(&runs.client));
    let login = runs.start(TokenMode::Reuse).await;
    assert!(!ProfileLock::is_login_open(
        &runs.runtime.locks_dir,
        &runs.client.name
    ));
    runs.server.let_answer.notify_one();
    runs.server.asked.notified().await;
    runs.server.let_answer.notify_one();
    runs.wait_for_open_login().await;
    login.abort();
}

/// The next `login --force` opened before the waiting run got the lock.
#[tokio::test]
#[serial_test::serial]
async fn the_token_of_a_login_is_used_beside_the_next_one() {
    let mut runs = Runs::new(PUBLIC_CLIENT);
    let good = runs.runtime.token_store.load("").await.unwrap().unwrap();
    runs.runtime.token_store = Arc::new(Store::expired(&runs.client));
    let (dir, name) = (&runs.runtime.locks_dir, &runs.client.name);
    let _holder = ProfileLock::acquire(dir, name, || {}).unwrap();
    let first = ProfileLock::mark_login(dir, name).unwrap();
    let both = async {
        tokio::join!(
            runs.runtime.ensure_token(&runs.client, TokenMode::Reuse),
            async {
                tokio::time::sleep(LOCK_POLL).await;
                runs.runtime.token_store.store("", &good).await.unwrap();
                drop(first);
                tokio::time::sleep(LOCK_POLL * 3).await;
                ProfileLock::mark_login(dir, name).unwrap()
            }
        )
    };
    let (output, _next) = tokio::time::timeout(Duration::from_secs(5), both)
        .await
        .expect("the run waited for the next login");
    assert!(output.unwrap().reused);
}

/// It waited for a refresh, and a login got the lock before it.
#[tokio::test]
#[serial_test::serial]
async fn a_waiting_run_sees_a_login_that_opens() {
    let runs = Runs::new(PUBLIC_CLIENT);
    let (dir, name) = (&runs.runtime.locks_dir, &runs.client.name);
    let _holder = ProfileLock::acquire(dir, name, || {}).unwrap();
    let both = async {
        tokio::join!(
            runs.runtime.ensure_token(&runs.client, TokenMode::Reuse),
            async { ProfileLock::mark_login(dir, name).unwrap() }
        )
    };
    let (output, _login) = tokio::time::timeout(Duration::from_secs(5), both)
        .await
        .expect("the run waited for the login");
    assert_eq!(output.unwrap().token.access_token, "old");
}
