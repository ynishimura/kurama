//! The variables of libpq, which the PostgreSQL driver reads on its own: a
//! `[db.*]` section says where a connection goes and whom it trusts, so they
//! are taken out of the environment before a database can be opened.

/// `PGHOSTADDR`, `PGSSLROOTCERT`, `PGOPTIONS` and every other `PG...` the
/// driver would add to a section. The driver has no way to be told not to
/// read them, or to unset the address one of them gave it.
///
/// Called from `main` while it is the only thread.
pub fn forget_libpq_variables() {
    for (name, _) in std::env::vars_os() {
        if name.as_encoded_bytes().starts_with(b"PG") {
            // SAFETY: no other thread exists yet that could read the
            // environment meanwhile.
            unsafe { std::env::remove_var(name) };
        }
    }
}
