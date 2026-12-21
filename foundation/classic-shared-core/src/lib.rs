//! CLASSIC Shared Core - Stateless pure Rust foundation for CLASSIC crates
//!
//! This crate provides the stateless pure Rust foundation used across CLASSIC crates,
//! including the single shared Tokio runtime (ONE RUNTIME RULE), [`GameId`], minimal
//! path primitives in [`path_core`], domain-neutral generic YAML helpers in [`yaml`],
//! and the loose version-parsing and PE version-extraction helpers in [`version`].
//!
//! # Architecture
//!
//! This is the stateless foundation layer with no binding-framework dependencies.
//! The C++ bridge is a separate adapter crate.
//!
//! # The ONE RUNTIME RULE
//!
//! All CLASSIC crates MUST use the shared runtime via [`get_runtime()`] to avoid deadlocks.
//! Creating additional runtimes will cause nested runtime panics and deadlocks.

use std::sync::LazyLock;
use tokio::runtime::Runtime;

// Module declarations
mod game_id;
pub mod path_core;
pub mod version;
pub mod yaml;

// Re-export key types
pub use game_id::*;

/// Shared tokio runtime for all async operations (ONE RUNTIME RULE)
///
/// This is the ONLY runtime that should exist in the entire application.
/// All CLASSIC crates MUST use this runtime via [`get_runtime()`] to avoid deadlocks.
///
/// # Architecture
///
/// - Single multi-threaded runtime shared across all crates
/// - Worker threads = available parallelism (or 4 as fallback)
/// - Enables I/O and time drivers
/// - Prevents deadlocks from multiple runtimes
///
/// # Usage
///
/// ```rust,no_run
/// use classic_shared_core::get_runtime;
///
/// let result = get_runtime().block_on(async {
///     // Your async code here
///     tokio::fs::read_to_string("file.txt").await
/// });
/// ```
pub(crate) static RUNTIME: LazyLock<Runtime> = LazyLock::new(|| {
    let worker_threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);

    // This is the one sanctioned Tokio runtime in CLASSIC; the workspace
    // clippy.toml disallows runtime construction everywhere else.
    #[allow(clippy::disallowed_methods)]
    let mut builder = tokio::runtime::Builder::new_multi_thread();
    builder
        .worker_threads(worker_threads)
        .enable_io()
        .enable_time()
        .thread_name("tokio-worker")
        .build()
        .expect("Failed to create Tokio runtime")
});

/// Get a reference to the global runtime
///
/// Use this function in all CLASSIC crates instead of creating new runtimes.
///
/// # Examples
///
/// ```rust,no_run
/// use classic_shared_core::get_runtime;
///
/// // Use the shared runtime for async operations
/// pub fn read_file(path: String) -> Result<String, std::io::Error> {
///     get_runtime().block_on(async move {
///         tokio::fs::read_to_string(path).await
///     })
/// }
/// ```
///
/// # The ONE RUNTIME RULE
///
/// Never create your own runtime with `Runtime::new()` or `tokio::runtime::Builder`.
/// Always use this function to get the shared runtime.
pub fn get_runtime() -> &'static Runtime {
    &RUNTIME
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
