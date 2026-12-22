//! Logging bridge for CXX FFI.
//!
//! Initializes `env_logger` (honoring `RUST_LOG` with an `"info"` default) and
//! forwards C++ warning messages through Rust's `log` facade.

const DEFAULT_LOG_FILTER: &str = "info";

fn init_logging() {
    let mut builder = env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or(DEFAULT_LOG_FILTER),
    );
    let _ = builder.try_init();
}

fn log_warning(message: &str) {
    log::warn!("{message}");
}

#[cxx::bridge(namespace = "classic::message")]
mod ffi {
    extern "Rust" {
        fn init_logging();
        fn log_warning(message: &str);
    }
}

#[cfg(test)]
#[path = "message_tests.rs"]
mod tests;
