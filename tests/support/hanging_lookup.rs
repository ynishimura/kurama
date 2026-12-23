//! Builds `tests/fakes/hanging_lookup.c`, which kurama is started with when a
//! scenario needs a host name that is being looked up.

use std::process::Command;
use std::sync::OnceLock;

/// The variable that preloads the library, and the library.
pub fn preload() -> (&'static str, &'static str) {
    static LIBRARY: OnceLock<String> = OnceLock::new();
    let variable = if cfg!(target_os = "macos") {
        "DYLD_INSERT_LIBRARIES"
    } else {
        "LD_PRELOAD"
    };
    (variable, LIBRARY.get_or_init(build))
}

fn build() -> String {
    let library = concat!(env!("CARGO_TARGET_TMPDIR"), "/hanging_lookup.so");
    // Another test binary may be building it, or running with it, meanwhile.
    let own = format!("{library}.{}", std::process::id());
    let source = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fakes/hanging_lookup.c");
    let built = Command::new("cc")
        .args(["-shared", "-fPIC", "-Wall", "-Werror", "-o", &own, source])
        .status();
    assert!(built.is_ok_and(|status| status.success()), "cc {source}");
    std::fs::rename(own, library).expect("put the library in place");
    library.to_owned()
}
