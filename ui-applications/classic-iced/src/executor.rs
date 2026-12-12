//! Isolated Iced `Executor` backed by CLASSIC's single shared Tokio runtime.
//!
//! `AGENTS.md` rule 5 requires every crate in the workspace to share the one Tokio runtime
//! provided by `classic_shared_core::get_runtime()`. Iced's built-in `tokio` feature constructs
//! its own independent runtime, so `classic-iced` disables `iced/tokio` and `iced/thread-pool`
//! and attaches [`SharedTokioExecutor`] via `Daemon::executor::<SharedTokioExecutor>()`.
//!
//! This file is the **sole** production module in `classic-iced` permitted to call
//! `classic_shared_core::get_runtime().spawn(...)` or `get_runtime().block_on(...)`
//! (enforced by `tests/shared_runtime_audit.rs`).

use std::future::Future;

use iced::Executor;

/// Zero-sized Iced [`Executor`] delegating all futures and runtime context entry to
/// [`classic_shared_core::get_runtime()`].
#[derive(Debug, Clone, Copy, Default)]
pub struct SharedTokioExecutor;

impl Executor for SharedTokioExecutor {
    fn new() -> Result<Self, futures::io::Error> {
        // Touch the shared runtime eagerly so any runtime initialization happens here.
        let _ = classic_shared_core::get_runtime();
        Ok(Self)
    }

    fn spawn(&self, future: impl Future<Output = ()> + Send + 'static) {
        drop(classic_shared_core::get_runtime().spawn(future));
    }

    fn block_on<T>(&self, future: impl Future<Output = T>) -> T {
        classic_shared_core::get_runtime().block_on(future)
    }

    fn enter<R>(&self, f: impl FnOnce() -> R) -> R {
        let _guard = classic_shared_core::get_runtime().enter();
        f()
    }
}

#[cfg(test)]
#[path = "executor_tests.rs"]
mod tests;
