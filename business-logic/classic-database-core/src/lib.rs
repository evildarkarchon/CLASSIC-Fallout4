//! CLASSIC Database Core - Pure Rust FormID Value Lookup facade
//!
//! This crate exposes the strict [`FormIdValueLookup`] facade over internal
//! async SQLite connection pools for CLASSIC business-logic consumers.
//!
//! ## Features
//! - Strict `FormIdValueLookup` facade (`Disabled`, `Missing`, `Found`, and typed errors)
//! - TRUE ASYNC SQLite connection pooling with sqlx (read-only, shared-runtime compatible)
//! - TTL-based bounded query caching with proactive cleanup
//! - Stable-shape `UNION ALL` batch query optimization
//! - Multi-database lookup with upfront table validation and cached table presence

mod formid_value_lookup;
mod pool_sqlx;

pub use formid_value_lookup::{
    FormIdValueLookup, FormIdValueLookupEntry, FormIdValueLookupError,
    FormIdValueLookupInMemoryReply, FormIdValueLookupOutcome,
};
