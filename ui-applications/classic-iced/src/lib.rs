//! Pure-Rust Iced desktop frontend library for CLASSIC.
//!
//! Exposes the thin shell router [`app::App`], scoped [`message::Message`],
//! [`executor::SharedTokioExecutor`], Variant A Command Workbench [`theme`], [`assets`],
//! [`single_instance`], [`startup`], shared [`shell`], reusable [`widgets`], and vertical
//! [`workspaces`] modules so both the thin `classic-iced` binary and headless
//! `iced_test::Simulator` integration tests drive the exact same types.

#![deny(unsafe_code)]

pub mod app;
pub mod assets;
pub mod executor;
pub mod message;
pub mod shell;
pub mod single_instance;
pub mod startup;
pub mod theme;
pub mod widgets;
pub mod workspaces;
