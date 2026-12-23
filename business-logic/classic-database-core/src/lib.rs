//! CLASSIC Database Core - Pure Rust FormID Value Lookup facade
//!
//! This crate exposes the strict [`FormIdValueLookup`] facade over an internal
//! run-scoped async SQLite engine for CLASSIC business-logic consumers.
//!
//! ## Features
//! - Strict `FormIdValueLookup` facade (`Disabled`, `Missing`, `Found`, and typed errors)
//! - TRUE ASYNC SQLite connection pooling with sqlx (read-only, shared-runtime compatible)
//! - Run-scoped bounded FIFO caching for hits and negative misses
//! - Pre-chunk deduplicated 5-bucket `UNION ALL` batch query optimization
//! - Deterministic caller-order multi-database lookup with open-time table probing

mod formid_value_lookup;
mod sqlite_engine;

pub use formid_value_lookup::{
    FormIdValueLookup, FormIdValueLookupEntry, FormIdValueLookupError,
    FormIdValueLookupInMemoryReply, FormIdValueLookupOutcome,
};
