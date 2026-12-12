//! Pure-Rust Iced desktop frontend library for CLASSIC.
//!
//! Exposes the MVU [`app::App`], [`message::Message`], [`executor::SharedTokioExecutor`],
//! Variant A Command Workbench [`theme`], [`assets`], [`single_instance`], [`startup`],
//! [`state`], [`views`], [`widgets`], and [`workflows`] modules so both the thin `classic-iced`
//! binary and headless `iced_test::Simulator` integration tests drive the exact same types.

#![deny(unsafe_code)]

pub mod app;
pub mod assets;
pub mod executor;
pub mod message;
pub mod single_instance;
pub mod startup;
pub mod state;
pub mod theme;
pub mod views;
pub mod widgets;
pub mod workflows;
