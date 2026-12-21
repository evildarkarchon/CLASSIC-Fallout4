//! Domain-neutral path validation and OS cache-root primitives (Pure Rust).
//!
//! This module owns CLASSIC's minimal stateless path primitives:
//!
//! - **Directory kind validation**: [`validate_is_directory`]
//! - **Restricted system/root path check**: [`is_restricted_system_path`]
//! - **Path error type**: [`PathError`]
//! - **OS cache root**: [`user_cache_root`] / [`user_cache_root_with_env`],
//!   [`non_empty_env_var`], and [`CacheRootUnavailable`]
//!
//! These primitives know nothing about games, documents folders, custom-scan
//! folder rules, or settings: game/documents discovery and setup/scan path
//! policy stay with their domain owners (`classic-scangame-core` and
//! `classic-scanlog-core`), which build on the primitives here.

mod cache_root;
mod error;
mod validation;

pub use cache_root::{
    CacheRootUnavailable, non_empty_env_var, user_cache_root, user_cache_root_with_env,
};
pub use error::PathError;
pub use validation::{is_restricted_system_path, validate_is_directory};
