//! The AWS profiles: `loader` reads the AWS files, `parser` makes profiles of
//! their text, and `manager` says which there are and finds one by name.

pub mod loader;
pub mod manager;
pub mod parser;

pub use manager::{find_profile, list_profiles, listed_profiles, load_profiles, named_profiles};
