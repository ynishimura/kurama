//! Compile the dialog that asks the person at this Mac, embed the signed,
//! version-matched httpfs extension and compile the exception boundary. The
//! case tests are not generated here: a build script
//! that listed them would rerun, and rebuild the whole package, whenever a
//! case changed. `tests/cases.rs` finds them when it runs instead.
#[cfg(feature = "analytics")]
use sha2::{Digest, Sha256};
#[cfg(feature = "analytics")]
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

#[cfg(feature = "analytics")]
const HTTPFS_VERSION: &str = "2.0.1";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    build_device_owner_dialog();
    #[cfg(feature = "analytics")]
    build_analytics();
}

fn build_device_owner_dialog() {
    const SOURCE: &str = "src/adapters/device_owner.m";
    println!("cargo:rerun-if-changed={SOURCE}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    cc::Build::new()
        .file(SOURCE)
        .flag("-fobjc-arc")
        .compile("kurama_device_owner");
    for framework in [
        "CoreGraphics",
        "Foundation",
        "LocalAuthentication",
        "Security",
    ] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}

#[cfg(feature = "analytics")]
fn build_analytics() {
    println!("cargo:rerun-if-changed=src/adapters/duckdb/type_bridge.cpp");
    println!("cargo:rerun-if-env-changed=KURAMA_HTTPFS_ARCHIVE");
    println!("cargo:rustc-env=KURAMA_HTTPFS_VERSION={HTTPFS_VERSION}");
    // A linked library is found at run time through its directory, recorded
    // in every binary: cargo's loader path does not survive a run through
    // /bin/zsh or /bin/sh, which drop DYLD_* on macOS.
    #[cfg(not(feature = "bundled-duckdb"))]
    {
        println!("cargo:rerun-if-env-changed=DUCKDB_LIB_DIR");
        println!("cargo:rerun-if-env-changed=DUCKDB_INCLUDE_DIR");
        let dir = PathBuf::from(env::var_os("DUCKDB_LIB_DIR").unwrap_or_default());
        let headers = env::var_os("DUCKDB_INCLUDE_DIR").map_or_else(|| dir.clone(), PathBuf::from);
        // Said here, before the C++ below fails on a header it cannot find.
        assert!(
            headers.join("duckdb.h").is_file(),
            "no DuckDB library at {:?}: run `scripts/dev-analytics.sh env` (or `mise run setup`) once, \
             which downloads and verifies it, or build what ships with --features bundled-duckdb",
            headers
        );
        // A release build is one to keep (`cargo install --path .`): linked
        // to the development library, it would stop starting once
        // `cargo clean` or a removed worktree took that library away.
        // Compared resolved: `cargo install --path ..` keeps the `..` in the
        // value `.cargo/config.toml` gives, and the library is a symlink.
        let development = Path::new(&env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("target");
        let linked_to_development = dir
            .canonicalize()
            .ok()
            .zip(development.canonicalize().ok())
            .is_some_and(|(dir, development)| dir.starts_with(development));
        assert!(
            env::var("PROFILE").as_deref() != Ok("release") || !linked_to_development,
            "a release build would load DuckDB from {:?}, this checkout's development library: \
             build what ships with --features bundled-duckdb \
             (cargo install --locked --path . --features bundled-duckdb, or cargo xtask install-signed)",
            dir
        );
        println!("cargo:rustc-link-arg=-Wl,-rpath,{}", dir.display());
    }
    let include = PathBuf::from(env::var_os("DEP_DUCKDB_INCLUDE").expect("DuckDB headers required: run scripts/dev-analytics.sh env (or `mise run setup`) for the prebuilt library, or build with --features bundled-duckdb"));
    cc::Build::new()
        .cpp(true)
        .std("c++11")
        .include(include)
        .file("src/adapters/duckdb/type_bridge.cpp")
        .compile("kurama_type_bridge");
    let (platform, hash) = match env::var("TARGET").unwrap().as_str() {
        "aarch64-apple-darwin" => (
            "osx_arm64",
            "62d27c7ba72598151f89628d90ff93203db594bb9b22e853d2760eacc8c72b43",
        ),
        "x86_64-apple-darwin" => (
            "osx_amd64",
            "f7f512b71a5bcec58542b27e099a9bb934096570e549f9b8de487c01759374f2",
        ),
        "x86_64-unknown-linux-gnu" => (
            "linux_amd64",
            "c88a9686336b93d2cde3ef574ad7101f1c7be5396a2af8a6eb53c9cad1db2dc2",
        ),
        "aarch64-unknown-linux-gnu" => (
            "linux_arm64",
            "8ec5abca653685519743ebb6bc480b693b14860c49bf1bca9603108ae837aadd",
        ),
        "x86_64-unknown-linux-musl" => (
            "linux_amd64_musl",
            "4f7bf8659f37280075450a7ed0bf4bf59728854ef1023bc67024625856aad4b8",
        ),
        "aarch64-unknown-linux-musl" => (
            "linux_arm64_musl",
            "8df84563e689276d97a90f558c806b9671663177a0f9c510945ac09d8b727621",
        ),
        target => panic!("httpfs is not packaged for {target}"),
    };
    // DuckDB loads the extension with dlopen even though we embed its archive.
    if platform.ends_with("_musl")
        && env::var("CARGO_CFG_TARGET_FEATURE")
            .unwrap_or_default()
            .split(',')
            .any(|feature| feature == "crt-static")
    {
        panic!(
            "httpfs requires dynamic musl linking; build with RUSTFLAGS='-C target-feature=-crt-static'"
        );
    }
    let directory = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let output = directory.join(format!(
        "httpfs-{HTTPFS_VERSION}-{platform}.duckdb_extension.gz"
    ));
    let supplied = env::var_os("KURAMA_HTTPFS_ARCHIVE").map(PathBuf::from);
    if let Some(archive) = &supplied {
        println!("cargo:rerun-if-changed={}", archive.display());
    }
    if supplied.is_some() || !matches_hash(&output, hash) {
        let partial = output.with_extension("part");
        if let Some(archive) = &supplied {
            fs::copy(archive, &partial).expect("copy httpfs archive to staging file");
        } else {
            let url = format!(
                "https://extensions.duckdb.org/v{HTTPFS_VERSION}/{platform}/httpfs.duckdb_extension.gz"
            );
            let status = Command::new("curl")
                .args([
                    "--fail",
                    "--silent",
                    "--show-error",
                    "--location",
                    "--proto",
                    "=https",
                    "--proto-redir",
                    "=https",
                    "--max-time",
                    "120",
                    "--output",
                ])
                .arg(&partial)
                .arg(url)
                .status()
                .expect("curl is needed at build time, or set KURAMA_HTTPFS_ARCHIVE");
            if !status.success() {
                let _ = fs::remove_file(&partial);
                panic!("httpfs download failed; set KURAMA_HTTPFS_ARCHIVE for an offline build");
            }
        }
        if !matches_hash(&partial, hash) {
            let _ = fs::remove_file(&partial);
            panic!(
                "httpfs SHA-256 mismatch for {}; staged archive discarded; retry the build or provide KURAMA_HTTPFS_ARCHIVE",
                output.display()
            );
        }
        fs::rename(&partial, &output).expect("publish verified httpfs archive");
    }
    println!(
        "cargo:rustc-env=KURAMA_HTTPFS_ARCHIVE_PATH={}",
        output.display()
    );
}

#[cfg(feature = "analytics")]
fn matches_hash(path: &Path, expected: &str) -> bool {
    fs::read(path).is_ok_and(|bytes| {
        Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
            == expected
    })
}
