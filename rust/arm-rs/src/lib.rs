//! Rust implementation components for Automatic Ripping Machine.
//!
//! This crate is intentionally side-by-side with the existing Python application.
//! It does not replace or mutate the legacy ARM database schema.

pub mod config;
pub mod drive;
pub mod makemkv;
pub mod metadata;
pub mod process;
pub mod ripper;
pub mod server;
pub mod store;
