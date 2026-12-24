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
mod aws_connector;
pub mod connect_aws;
pub mod connect_aws_view;
pub mod connect_rows;
pub mod effects;
pub mod home_list;
mod home_view;
pub mod list_keys;
pub mod messages;
pub mod palette;
pub mod palette_items;
mod palette_loader;
pub mod palette_view;
mod provider_writer;
pub mod requests;
pub mod role_picker;
pub mod row_loader;
mod row_state;
pub mod rows;
pub mod runtime;
pub mod update;
pub mod view;

pub use aws_connector::sign_in;
pub use runtime::TeaRuntime;
