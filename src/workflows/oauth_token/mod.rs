//! OAuth token workflow: a usable token for one `[auth.*]` source.
//!
//! `kurama login`, `kurama token`, `kurama env` / `exec` on an auth source
//! and `kurama api` all run it. A usable stored token ends the workflow at
//! once; an expired one with a refresh token is refreshed; otherwise the
//! source's grant runs, which for `authorization_code` and `device_code`
//! needs a person and therefore a terminal. A stored token counts only when
//! the configuration as it is now got it (`TokenBinding`): one issued under
//! an edited section is as good as none.
//!
//! ```text
//! Start -> LoadToken --usable--> Completed { reused: true }
//!             | expired + refresh token          | none / expired
//!             v                                   v
//!          [Discover] -> [ResolveSecret] -> Refresh --ok--> Completed + StoreToken
//!                                             | the refresh token is over (`invalid_grant`)
//!                                             v
//!          [Discover] -> [ResolveSecret] -> grant:
//!             authorization_code: Listen -> Authorize -> WaitForCallback -> Exchange
//!             device_code:        RequestDeviceCode -> ShowDeviceCode -> (Sleep -> Poll)*
//!             client_credentials: RequestToken
//!          every grant ends in Completed + StoreToken
//! ```
//!
//! Without a terminal a grant that needs a person fails with
//! `TokenFailure::LoginRequired` before anything is requested. Where a refresh
//! fails for another reason (the server is busy, the client secret is wrong), such
//! a grant does not follow, and the stored token stays: nothing was said against
//! its refresh token. A grant that needs nobody follows any answer without a
//! token. A client secret that cannot be read is no event: the run ends with the
//! resolver's own error, which says more than this workflow could repeat.

mod transitions;
mod types;

pub use transitions::{is_reusable, step};
pub use types::{
    TokenEffect, TokenEvent, TokenFailure, TokenInput, TokenMode, TokenOutput, TokenState,
};

#[cfg(test)]
mod tests;
