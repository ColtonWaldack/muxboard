//! Shared logic for the muxboard daemon, CLI and app.

pub mod attention;
pub mod config;
pub mod gitx;
pub mod ipc;
pub mod launch;
pub mod model;
pub mod opener;
pub mod paths;
#[cfg(windows)]
mod peer;
pub mod project;
pub mod protocol;
pub mod scanner;
pub mod shellint;
pub mod status;
pub mod title;
