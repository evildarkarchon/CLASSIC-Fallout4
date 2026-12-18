//! Crate-private wall-clock seam for deterministic fallback-TTL testing.

use std::time::SystemTime;

/// Minimal clock abstraction for fallback-cache TTL checks.
pub(crate) trait Clock: Send + Sync {
    /// Returns the current wall-clock timestamp.
    fn now(&self) -> SystemTime;
}

/// Production wall clock backed by [`SystemTime::now`].
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> SystemTime {
        SystemTime::now()
    }
}

#[cfg(test)]
#[path = "clock_tests.rs"]
pub(crate) mod tests;
