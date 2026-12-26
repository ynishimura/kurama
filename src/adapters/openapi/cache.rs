//! The cache of API descriptions fetched from a URL, under
//! `~/.cache/kurama/openapi/`: `public/` holds the ones fetched without a
//! credential, and one directory per account the ones its credential fetched,
//! which no other account reads; those fetched with the `headers` of an API
//! have one per set of headers. `<key>.json` holds the URL, the validators
//! the server sent (`ETag`, `Last-Modified`) and the fetch time; `<key>.body`
//! holds the document as received. Nothing else: no credential, no token,
//! no header of the request that fetched it. Its files have mode 600.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::domain::types::Timestamp;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::adapters::profile_lock::ProfileLock;

/// One cached document with what is needed to revalidate it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedSpec {
    pub url: String,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub fetched_at: Timestamp,
    pub body: Vec<u8>,
}

impl CachedSpec {
    /// A future timestamp is not trusted; a zero interval always revalidates.
    pub fn is_fresh(&self, now: Timestamp, interval: std::time::Duration) -> bool {
        now.is_within(self.fetched_at, interval)
    }
}

#[derive(Serialize, Deserialize)]
struct Metadata {
    url: String,
    etag: Option<String>,
    last_modified: Option<String>,
    fetched_at: Timestamp,
}

/// The copies of one owner, or the public ones.
#[derive(Clone)]
pub struct SpecCache {
    dir: PathBuf,
}

impl SpecCache {
    /// The part of the cache at `root` that belongs to `owner`
    /// (`ApiDescription::cache_owner`); without one, the part every public description shares.
    pub fn new(root: &Path, owner: Option<&str>) -> Self {
        Self {
            dir: root.join(owner.map_or_else(|| "public".to_owned(), cache_key)),
        }
    }

    /// The cached document for `url`, `None` when there is none or the
    /// entry cannot be read (it is fetched again then).
    pub fn load(&self, url: &str) -> Option<CachedSpec> {
        self.read(url).ok().flatten()
    }

    /// The cached document for `url`: `None` when nothing was stored, an
    /// error naming the file when what is stored cannot be read back.
    pub fn read(&self, url: &str) -> Result<Option<CachedSpec>, String> {
        let (metadata_path, body_path) = self.paths(url);
        if !metadata_path.exists() {
            return Ok(None);
        }
        let metadata = read_metadata(&metadata_path)
            .map_err(|error| format!("{}: {error}", metadata_path.display()))?;
        if metadata.url != url {
            return Err(format!(
                "{}: holds the description of another URL",
                metadata_path.display()
            ));
        }
        let body = std::fs::read(&body_path)
            .map_err(|error| format!("read {}: {error}", body_path.display()))?;
        Ok(Some(CachedSpec {
            url: metadata.url,
            etag: metadata.etag,
            last_modified: metadata.last_modified,
            fetched_at: metadata.fetched_at,
            body,
        }))
    }

    /// Serialize writers and replace each file whole, so readers never see partial bytes.
    #[cfg(test)]
    pub fn store(&self, entry: &CachedSpec) -> Result<(), String> {
        self.store_with_wait(entry, || {})
    }

    /// The async caller's blocking-safe entry point. The callback runs only
    /// when another process already owns the cache lock.
    pub async fn store_async<F>(&self, entry: &CachedSpec, on_wait: F) -> Result<(), String>
    where
        F: FnOnce() + Send + 'static,
    {
        let cache = self.clone();
        let entry = entry.clone();
        tokio::task::spawn_blocking(move || cache.store_with_wait(&entry, on_wait))
            .await
            .map_err(|error| format!("cache lock worker failed: {error}"))?
    }

    fn store_with_wait(&self, entry: &CachedSpec, on_wait: impl FnOnce()) -> Result<(), String> {
        let _lock = self.lock_entry(&entry.url, on_wait)?;
        let (metadata_path, body_path) = self.paths(&entry.url);
        // Every copy was beside this directory once, and readable by others.
        let key = cache_key(&entry.url);
        for old in [format!("{key}.json"), format!("{key}.body")] {
            let _ = std::fs::remove_file(self.dir.with_file_name(old));
        }
        replace_file(&body_path, &entry.body)?;
        let metadata = Metadata {
            url: entry.url.clone(),
            etag: entry.etag.clone(),
            last_modified: entry.last_modified.clone(),
            fetched_at: entry.fetched_at,
        };
        write_metadata(&metadata_path, &metadata)
    }

    /// Renew only the generation the server validated; a concurrent refresh wins.
    /// A 304 must never write the response body from an older in-memory copy.
    #[cfg(test)]
    pub fn update_fetched_at(
        &self,
        expected: &CachedSpec,
        fetched_at: Timestamp,
    ) -> Result<(), String> {
        self.update_fetched_at_with_wait(expected, fetched_at, || {})
    }

    /// Async counterpart that keeps the synchronous lock off the runtime thread.
    pub async fn update_fetched_at_async<F>(
        &self,
        expected: &CachedSpec,
        fetched_at: Timestamp,
        on_wait: F,
    ) -> Result<(), String>
    where
        F: FnOnce() + Send + 'static,
    {
        let cache = self.clone();
        let expected = expected.clone();
        tokio::task::spawn_blocking(move || {
            cache.update_fetched_at_with_wait(&expected, fetched_at, on_wait)
        })
        .await
        .map_err(|error| format!("cache lock worker failed: {error}"))?
    }

    fn update_fetched_at_with_wait(
        &self,
        expected: &CachedSpec,
        fetched_at: Timestamp,
        on_wait: impl FnOnce(),
    ) -> Result<(), String> {
        let _lock = self.lock_entry(&expected.url, on_wait)?;
        let (path, _) = self.paths(&expected.url);
        let mut current = read_metadata(&path)?;
        if current.url != expected.url
            || current.etag != expected.etag
            || current.last_modified != expected.last_modified
            || current.fetched_at != expected.fetched_at
        {
            return Ok(());
        }
        current.fetched_at = fetched_at;
        write_metadata(&path, &current)
    }

    fn lock_entry(&self, url: &str, on_wait: impl FnOnce()) -> Result<ProfileLock, String> {
        ProfileLock::acquire(&self.dir, &cache_key(url), on_wait)
            .map_err(|error| format!("lock cache {}: {error}", self.dir.display()))
    }

    /// The metadata and the body file of `url`.
    pub fn paths(&self, url: &str) -> (PathBuf, PathBuf) {
        let key = cache_key(url);
        (
            self.dir.join(format!("{key}.json")),
            self.dir.join(format!("{key}.body")),
        )
    }
}

fn read_metadata(path: &Path) -> Result<Metadata, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("read {}: {error}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|error| error.to_string())
}

fn write_metadata(path: &Path, metadata: &Metadata) -> Result<(), String> {
    replace_file(
        path,
        &serde_json::to_vec_pretty(metadata).map_err(|error| error.to_string())?,
    )
}

/// `bytes` at `path`, whole or not at all. The temporary file is created with
/// mode 600, which the rename keeps.
fn replace_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let write = || -> std::io::Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(path))?;
        file.write_all(bytes)?;
        file.persist(path)?;
        Ok(())
    };
    write().map_err(|error| format!("write {}: {error}", path.display()))
}

/// The first 16 hex digits of the SHA-256 of `text`: a stable file name.
fn cache_key(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    digest
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn freshness_rejects_future_timestamps_and_expires_at_the_interval() {
        let now = Timestamp::from_timestamp(1_800_000_000, 0).unwrap();
        for (age, expected) in [
            (-1, false),
            (0, true),
            (3599, true),
            (3600, false),
            (3601, false),
        ] {
            let cached = CachedSpec {
                url: "https://example.com/spec.json".into(),
                etag: None,
                last_modified: None,
                body: Vec::new(),
                fetched_at: now - crate::domain::types::TimeDelta::seconds(age),
            };
            assert_eq!(
                cached.is_fresh(now, std::time::Duration::from_secs(3600)),
                expected,
                "age={age}"
            );
            assert!(
                !cached.is_fresh(now, std::time::Duration::ZERO),
                "zero interval, age={age}"
            );
        }
    }

    #[test]
    fn a_stored_document_is_loaded_back_with_its_validators() {
        let dir = tempfile::tempdir().unwrap();
        let cache = SpecCache::new(&dir.path().join("openapi"), None);
        let url = "https://example.com/openapi.json";
        assert!(cache.load(url).is_none());
        let entry = CachedSpec {
            url: url.into(),
            etag: Some("\"abc\"".into()),
            last_modified: Some("Wed, 17 Sep 2026 00:00:00 GMT".into()),
            fetched_at: Timestamp::from_timestamp(1_800_000_000, 0).unwrap(),
            body: b"{\"openapi\":\"3.0.0\"}".to_vec(),
        };
        cache.store(&entry).unwrap();
        assert_eq!(cache.load(url), Some(entry.clone()));
        assert!(cache.load("https://example.com/other.json").is_none());
        let (metadata, body) = cache.paths(url);
        assert_eq!(
            metadata.file_name().unwrap(),
            format!("{}.json", cache_key(url)).as_str()
        );
        assert_eq!(std::fs::read(body).unwrap(), entry.body);
        let metadata = std::fs::read_to_string(metadata).unwrap();
        assert!(metadata.contains("\"etag\": \"\\\"abc\\\"\""), "{metadata}");
        let files: Vec<_> = std::fs::read_dir(&cache.dir)
            .unwrap()
            .map(|file| file.unwrap())
            .collect();
        assert_eq!(
            files.len(),
            3,
            "temporary files are renamed away: {files:?}"
        );
        for file in files {
            let mode = file.metadata().unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "{file:?}");
        }
    }

    /// Of one URL there is a copy per account and a public one, and each is
    /// read as what it is only.
    #[test]
    fn a_copy_belongs_to_the_account_that_fetched_it() {
        let root = tempfile::tempdir().unwrap();
        let copy = |body: &str| CachedSpec {
            url: "https://example.com/openapi.json".into(),
            etag: None,
            last_modified: None,
            fetched_at: Timestamp::from_timestamp(1, 0).unwrap(),
            body: body.into(),
        };
        let accounts = [Some("[a]"), Some("[b]"), None];
        for account in accounts {
            let cache = SpecCache::new(root.path(), account);
            assert_eq!(cache.load(&copy("").url), None, "{account:?}");
            cache.store(&copy(&format!("{account:?}"))).unwrap();
        }
        for account in accounts {
            let cache = SpecCache::new(root.path(), account);
            assert_eq!(
                cache.load(&copy("").url),
                Some(copy(&format!("{account:?}")))
            );
        }
    }

    /// Before the copies were kept by account, every one was at the root of
    /// the cache, readable by others and whoever had fetched it.
    #[test]
    fn a_copy_at_the_root_of_the_cache_is_no_copy_and_goes_with_the_next_fetch() {
        let root = tempfile::tempdir().unwrap();
        let cache = SpecCache::new(root.path(), Some("[a]"));
        let old_files = |url: &str| {
            let key = cache_key(url);
            [format!("{key}.json"), format!("{key}.body")].map(|name| root.path().join(name))
        };
        let [url, other] = ["https://example.com/a", "https://example.com/b"];
        for url in [url, other] {
            let [metadata, body] = old_files(url);
            let old = format!(r#"{{"url":"{url}","fetched_at":"2026-01-01T00:00:00Z"}}"#);
            std::fs::write(metadata, old).unwrap();
            std::fs::write(body, "{}").unwrap();
            assert_eq!(cache.read(url), Ok(None));
        }
        let fetched = CachedSpec {
            url: url.into(),
            etag: None,
            last_modified: None,
            fetched_at: Timestamp::from_timestamp(1, 0).unwrap(),
            body: Vec::new(),
        };
        cache.store(&fetched).unwrap();
        assert_eq!(cache.load(url), Some(fetched));
        assert_eq!(old_files(url).map(|file| file.exists()), [false, false]);
        assert_eq!(old_files(other).map(|file| file.exists()), [true, true]);
    }

    #[test]
    fn a_corrupt_entry_is_treated_as_absent() {
        let dir = tempfile::tempdir().unwrap();
        let cache = SpecCache::new(dir.path(), None);
        let url = "https://example.com/openapi.yaml";
        let (metadata, body) = cache.paths(url);
        std::fs::create_dir(dir.path().join("public")).unwrap();
        std::fs::write(&metadata, "not json").unwrap();
        std::fs::write(&body, "x").unwrap();
        assert!(cache.load(url).is_none());
        std::fs::write(
            &metadata,
            "{\"url\":\"https://elsewhere\",\"fetched_at\":\"2026-01-01T00:00:00Z\"}",
        )
        .unwrap();
        assert!(cache.load(url).is_none(), "a key collision is not trusted");
        let error = cache.read(url).unwrap_err();
        assert!(error.contains(&metadata.display().to_string()), "{error}");
        std::fs::write(&metadata, "not json").unwrap();
        let error = cache.read(url).unwrap_err();
        assert!(
            error.starts_with(&metadata.display().to_string()),
            "{error}"
        );
        assert_eq!(cache.read("https://example.com/other.yaml"), Ok(None));
    }

    #[test]
    fn revalidation_updates_only_matching_metadata_and_never_the_body() {
        let dir = tempfile::tempdir().unwrap();
        let cache = SpecCache::new(dir.path(), None);
        let original = CachedSpec {
            url: "https://example.com/openapi.json".into(),
            etag: Some("v1".into()),
            last_modified: Some("old date".into()),
            fetched_at: Timestamp::from_timestamp(1, 0).unwrap(),
            body: b"original".to_vec(),
        };
        cache.store(&original).unwrap();
        let (metadata, body) = cache.paths(&original.url);
        let body_time = std::fs::metadata(&body).unwrap().modified().unwrap();
        let renewed = Timestamp::from_timestamp(4, 0).unwrap();
        cache.update_fetched_at(&original, renewed).unwrap();
        assert_eq!(cache.load(&original.url).unwrap().fetched_at, renewed);
        assert_eq!(std::fs::read(&body).unwrap(), original.body);
        assert_eq!(
            std::fs::metadata(&body).unwrap().modified().unwrap(),
            body_time
        );

        for (field, value) in [
            ("url", "https://another.example/spec"),
            ("etag", "v2"),
            ("last_modified", "new date"),
            ("fetched_at", "1970-01-01T00:00:03Z"),
        ] {
            cache.store(&original).unwrap();
            let mut changed: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&metadata).unwrap()).unwrap();
            changed[field] = serde_json::Value::String(value.into());
            let bytes = serde_json::to_vec(&changed).unwrap();
            std::fs::write(&metadata, &bytes).unwrap();
            cache.update_fetched_at(&original, renewed).unwrap();
            assert_eq!(
                std::fs::read(&metadata).unwrap(),
                bytes,
                "{field} differs from the validated generation"
            );
        }
    }

    #[test]
    fn keys_are_stable_and_distinct() {
        assert_eq!(cache_key("https://a/x").len(), 16);
        assert_eq!(cache_key("https://a/x"), cache_key("https://a/x"));
        assert_ne!(cache_key("https://a/x"), cache_key("https://a/y"));
    }
}
