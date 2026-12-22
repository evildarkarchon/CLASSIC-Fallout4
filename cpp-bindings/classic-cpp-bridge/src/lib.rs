//! classic-cpp-bridge: CXX FFI bindings for CLASSIC
//!
//! This crate exposes all CLASSIC business-logic crates to C++ via CXX FFI.
//! It is a thin adapter: business logic stays in the Rust core crates.
//!
//! # Architecture
//!
//! ```text
//! C++ Qt App  <-->  CXX FFI  <-->  classic-cpp-bridge (staticlib)  <-->  Rust core crates
//!                                   11 bridge modules
//!                                   Opaque types + shared DTOs
//!                                   shared-runtime helpers for async wrapping
//! ```
//!
//! # ONE RUNTIME RULE
//!
//! Synchronous bridge adapters use shared-runtime helpers such as
//! `runtime_support::block_on()` / `runtime_support::block_on_result()`.
//! Never create additional Tokio runtimes.
//!
//! # Modules
//!
//! ## Foundation (Wave 1)
//! - [`runtime`] - Tokio runtime management
//! - [`settings`] - Typed User Settings snapshots, startup preparation, and commits
//! - [`config`] - Installation Root discovery and Installed YAML Data Help popup loading
//!
//! ## Scanning (Wave 2)
//! - [`scanner`] - Crash log analysis (primary feature)
//!
//! ## File I/O (Wave 3)
//! - [`files`] - File operations, backups, log collection
//! - [`scangame`] - Game Setup Intake
//!
//! ## Rendering (Wave 6)
//! - [`markdown`] - Markdown-to-HTML conversion for report display
//!
//! ## Utilities (Wave 5)
//! - [`links`] - Curated Fallout 4 articles and safe-link classification
//! - [`update`] - First-party App Update Notification and YAML Data Update Channel
//! - [`message`] - Logging

#[cfg(windows)]
pub mod config;
#[cfg(windows)]
pub mod files;
#[cfg(windows)]
pub mod links;
#[cfg(windows)]
pub mod markdown;
#[cfg(windows)]
pub mod message;
#[cfg(windows)]
pub mod runtime;
#[cfg(windows)]
pub(crate) mod runtime_support;
#[cfg(windows)]
pub mod scangame;
#[cfg(windows)]
pub mod scanner;
#[cfg(windows)]
pub mod settings;
#[cfg(windows)]
pub mod shared;
#[cfg(windows)]
pub mod update;

#[cfg(not(windows))]
pub const CPP_BRIDGE_UNAVAILABLE: &str = "classic-cpp-bridge is only available on Windows targets";
