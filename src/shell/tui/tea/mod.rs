//! TEA (The Elm Architecture) implementation for TUI
//!
//! This module provides a functional architecture for the TUI:
//! - Message: User inputs and async results
//! - Model: Application state (immutable)
//! - Effect: Side effects as data
//! - update: Pure function (Model, Message) -> (Model, Vec<Effect>)
//! - view: Pure function Model -> View

pub mod add_provider;
pub mod add_provider_view;
pub mod effects;
pub mod messages;
pub mod palette;
pub mod palette_items;
mod palette_loader;
pub mod palette_view;
pub mod provider_offers;
mod provider_writer;
pub mod request_thread;
pub mod requests;
pub mod runtime;
pub mod source_loader;
pub mod sources;
pub mod update;
pub mod view;

pub use runtime::TeaRuntime;
