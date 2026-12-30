//! PowerWatch shared library: models, config, driver trait, state machine,
//! IPC protocol and alert dispatch.
//!
//! The daemon (`powerwatchd`) and CLI (`powerwatch`) both depend on this
//! crate; platform-specific UPS drivers live under `drivers/` and are
//! wired into the daemon at build time.

pub mod alert;
pub mod config;
pub mod driver;
pub mod error;
pub mod ipc;
pub mod models;
pub mod state;

pub use error::{Error, Result};

/// Crate/version string shared by daemon and CLI for IPC handshake.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
