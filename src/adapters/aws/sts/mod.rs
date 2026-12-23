//! AWS STS (Security Token Service) operations
//!
//! This module provides comprehensive support for AWS STS operations including:
//! - Role assumption
//! - Role chaining
//! - Caller identity retrieval
//! - The proxy `[aws] sts_proxy` names

mod proxy;
pub mod service;
mod signing_keys;

// Re-export commonly used types and functions
