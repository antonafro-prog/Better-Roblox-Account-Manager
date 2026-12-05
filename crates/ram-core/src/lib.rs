//! Core library shared by the Mastermind daemon, CLI and desktop UI.
//!
//! Everything that touches secrets, Roblox, the local Roblox install or the
//! operating system lives here so the three binaries stay thin.

pub mod backoff;
pub mod backup;
pub mod cleaner;
pub mod crypto;
pub mod daemon_info;
pub mod desktop;
pub mod error;
pub mod fflags;
pub mod governor;
pub mod logs;
pub mod model;
pub mod paths;
pub mod process;
pub mod roblox;
pub mod schedule;
pub mod slots;
pub mod store;
pub mod tiling;
pub mod totp;
pub mod vault;
pub mod webhook;

pub use error::{Error, Result};

pub const APP_NAME: &str = "Mastermind";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
