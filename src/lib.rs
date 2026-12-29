//! Finds what changed on fitgirl-repacks.site and keeps a small local list of it.
//!
//! `api` (the site's public WordPress API) → `parse` (post → [`parse::Repack`]) →
//! `store` (SQLite, change log), driven by `sync`. `main.rs` is only the command line.
//! The contract with the calling program is `docs/contract.md`.

pub mod api;
pub mod error;
pub mod parse;
pub mod store;
pub mod sync;

pub use error::{Error, Result};

/// Version of the JSON on stdout. Goes up only with a change that breaks a reader.
pub const SCHEMA_VERSION: u32 = 1;

/// A line for people, on stderr. stdout carries nothing but the JSON answer.
pub fn log(message: &str) {
    use std::io::Write;
    let _ = writeln!(std::io::stderr(), "{message}");
}
