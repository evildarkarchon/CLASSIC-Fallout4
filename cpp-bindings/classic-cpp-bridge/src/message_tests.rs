use super::*;

/// Verifies `init_logging` can be called repeatedly without panicking and activates `env_logger`.
#[test]
fn init_logging_is_idempotent() {
    init_logging();
    init_logging();

    if std::env::var_os("RUST_LOG").is_none() {
        assert!(log::log_enabled!(log::Level::Info));
        assert!(log::log_enabled!(log::Level::Warn));
    }
}

/// Verifies `log_warning` accepts non-empty and empty messages without panicking after init.
#[test]
fn log_warning_does_not_panic() {
    init_logging();
    log_warning("test warning message");
    log_warning("");
}
