//! Everything the launcher does that is not drawing: accounts, the list of versions,
//! verified downloads, Java, mod loaders, the group's server and starting the game.
//!
//! Nothing here depends on the interface, and what differs between systems is kept in
//! [`platform`] so the rest of the code reads the same on Windows and Linux.

pub mod account;
pub mod accounts;
pub mod boost;
pub mod captures;
pub mod crash;
pub mod download;
pub mod hash;
pub mod history;
pub mod horizon;
pub mod http;
pub mod install;
pub mod instance;
pub mod java;
pub mod journal;
pub mod launch;
pub mod loaders;
pub mod local_skin;
pub mod log_reader;
pub mod microsoft;
pub mod modrinth;
pub mod optifine;
pub mod paths;
pub mod performance;
pub mod platform;
pub mod profile;
pub mod realms;
pub mod server_list;
pub mod skins;
pub mod state;
pub mod storage;
pub mod task;
pub mod versions;

pub use anyhow::{Error, Result};
pub use log;

pub const LAUNCHER_NAME: &str = "EternalLauncher";
pub const LAUNCHER_VERSION: &str = env!("CARGO_PKG_VERSION");
