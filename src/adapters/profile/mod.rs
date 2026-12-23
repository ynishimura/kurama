//! Profile management module
//!
//! This module provides unified AWS profile management functionality including:
//! - Profile loading from the AWS config and credentials files
//! - Pure functions for profile operations
//!
//! # Architecture (Functional Core, Imperative Shell)
//!
//! ```text
//! ┌─────────────────────────────────────────────────┐
//! │           loader.rs (I/O Shell)                 │
//! │  Reads files, delegates to pure functions       │
//! └─────────────────────────────────────────────────┘
//!                      │
//!                      ▼
//! ┌─────────────────────────────────────────────────┐
//! │          parser.rs (Pure Core)                  │
//! │  parse_ini_content, parse_aws_profiles          │
//! └─────────────────────────────────────────────────┘
//!                      │
//!                      ▼
//! ┌─────────────────────────────────────────────────┐
//! │         manager.rs (Pure Functions)             │
//! │  named_profiles, find_profile                   │
//! └─────────────────────────────────────────────────┘
//! ```
//!
//! # Usage
//!
//! ```ignore
//! use kurama::adapters::profile::{load_profiles, find_profile};
//!
//! // Load profiles (I/O)
//! let profiles = load_profiles()?;
//!
//! // Pure operations
//! let prod = find_profile(&profiles, "prod");
//! ```

pub mod loader;
pub mod manager;
pub mod parser;

// Re-export I/O functions

// Re-export pure functions from manager
pub use manager::{find_profile, list_profiles, load_profiles, named_profiles};

// Re-export pure parser functions
