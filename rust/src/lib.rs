//! Shared setup commands for local stdio MCP servers, the Rust port of the Go and
//! Python packages in this repository: `doctor`, `setup`, `uninstall` and `update`, backed by one
//! catalog of MCP clients.
//!
//! `register` installs or removes a server's entry in client configs; `setup` runs a
//! tool's checks plus MCP registration and offers fixes. Both use [`CATALOG`] offline.

pub mod guide;
pub mod register;
pub mod setup;
pub mod update;

mod catalog;
mod config;
mod jsonc;
mod sys;

/// `clients.json` at this crate's revision: the MCP clients and where each keeps its
/// configuration. `register` and `setup` fall back to it offline.
pub const CATALOG: &[u8] = include_bytes!("../../clients.json");

/// Help text of `TOOL setup`, shared with the Go and Python ports.
pub const SETUP_USAGE: &str = include_str!("../../python/mcpkit/usage/setup.txt");
/// Help text of `TOOL uninstall`, shared with the Go and Python ports.
pub const UNINSTALL_USAGE: &str = include_str!("../../python/mcpkit/usage/uninstall.txt");
/// Help text of `TOOL update`, shared with the Go and Python ports.
pub const UPDATE_USAGE: &str = include_str!("../../python/mcpkit/usage/update.txt");
/// Help text of `TOOL doctor`, shared with the Go and Python ports.
pub const DOCTOR_USAGE: &str = include_str!("../../python/mcpkit/usage/doctor.txt");

/// An error with a message for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn err<T>(msg: impl Into<String>) -> Result<T> {
    Err(Error(msg.into()))
}
