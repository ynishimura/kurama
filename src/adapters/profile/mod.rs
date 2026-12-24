//! The AWS profiles: `loader` reads the AWS files, `parser` makes profiles of
//! their text, `manager` says which there are and finds one by name, and
//! `role_profiles` adds new ones to ~/.aws/config.

pub mod loader;
pub mod manager;
pub mod parser;
pub mod role_profiles;

pub use manager::{find_profile, list_profiles, listed_profiles, load_profiles, named_profiles};
