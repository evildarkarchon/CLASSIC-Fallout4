//! Process startup helpers: CLI probes, tracing/log rotation, Installation Root lookup,
//! and silent ADR-0011/ADR-0016 `UserSettings` preparation.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use classic_user_settings_core::{
    AutomaticBootstrapOutcome, AutomaticMigrationOutcome, UserSettings, prepare_interactive_startup,
};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;

/// Application version compiled from `CLASSIC Data/databases/CLASSIC Main.yaml` via `build.rs`.
pub const CLASSIC_APP_VERSION: &str = env!("CLASSIC_APP_VERSION");

/// Log filenames inside `%LOCALAPPDATA%\classic\classic-iced\data`.
pub const LOG_FILENAME: &str = "classic-iced.log";
pub const PREV_LOG_FILENAME: &str = "classic-iced.prev.log";

/// Default `tracing` filter directive when `RUST_LOG` is unset.
pub const DEFAULT_LOG_FILTER: &str =
    "info,wgpu=warn,naga=warn,winit=warn,iced_wgpu=warn,cosmic_text=warn";

/// Recognized CLI probe flag that exits immediately without acquiring the single-instance lock
/// or initializing Iced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliProbe {
    Version,
    Help,
}

/// Inspects process arguments (excluding `argv[0]`) for `--version`/`-V` or `--help`/`-h`.
pub fn parse_cli_probe<I, S>(args: I) -> Option<CliProbe>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    for arg in args {
        match arg.as_ref() {
            "--version" | "-V" => return Some(CliProbe::Version),
            "--help" | "-h" => return Some(CliProbe::Help),
            _ => {}
        }
    }
    None
}

/// Formats the stdout text printed for a [`CliProbe`].
pub fn format_cli_probe_output(probe: CliProbe) -> String {
    match probe {
        CliProbe::Version => format!("classic-iced {CLASSIC_APP_VERSION}"),
        CliProbe::Help => format!(
            "classic-iced {CLASSIC_APP_VERSION}\n\
             Usage: classic-iced [--help | -h] [--version | -V]\n\
             Launches the CLASSIC Iced desktop GUI when no probe flag is provided."
        ),
    }
}

/// Rotates an existing `classic-iced.log` to `classic-iced.prev.log` before opening a fresh log.
pub fn rotate_log_file(data_dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(data_dir)?;
    let current = data_dir.join(LOG_FILENAME);
    let previous = data_dir.join(PREV_LOG_FILENAME);
    if current.exists() {
        if previous.exists() {
            let _ = fs::remove_file(&previous);
        }
        fs::rename(&current, &previous)?;
    }
    Ok(())
}

/// Initializes `tracing-subscriber` + `tracing-log` writing timestamped logs via
/// `tracing_appender::non_blocking` to `<data_dir>/classic-iced.log` (with `.prev.log` rotation).
///
/// Debug builds also echo formatted log records to `stderr`. Returns the [`WorkerGuard`] which
/// the caller must retain for the process lifetime and drop before calling `std::process::exit`.
pub fn init_logging(data_dir: &Path) -> Option<WorkerGuard> {
    if let Err(err) = rotate_log_file(data_dir) {
        let _ = err;
        return None;
    }

    let log_path = data_dir.join(LOG_FILENAME);
    let file = fs::File::create(&log_path).ok()?;
    let (writer, guard) = tracing_appender::non_blocking(file);

    // Bridge `log::*` records (from `classic-message-core`, `wgpu`, `winit`, etc.) into `tracing`.
    let _ = tracing_log::LogTracer::init();

    let env_filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(DEFAULT_LOG_FILTER));

    let file_layer = tracing_subscriber::fmt::layer()
        .with_writer(writer)
        .with_ansi(false)
        .with_target(true);

    #[cfg(debug_assertions)]
    {
        let stderr_layer = tracing_subscriber::fmt::layer()
            .with_writer(std::io::stderr)
            .with_target(true);
        let _ = tracing_subscriber::registry()
            .with(env_filter)
            .with(file_layer)
            .with(stderr_layer)
            .try_init();
    }

    #[cfg(not(debug_assertions))]
    {
        let _ = tracing_subscriber::registry()
            .with(env_filter)
            .with(file_layer)
            .try_init();
    }

    Some(guard)
}

/// No Installation Root was found from this process's executable folder or working directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallationRootNotFound {
    pub executable_dir: Option<PathBuf>,
    pub working_dir: Option<PathBuf>,
}

impl fmt::Display for InstallationRootNotFound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let describe = |path: &Option<PathBuf>| {
            path.as_deref().map_or_else(
                || "(unavailable)".to_owned(),
                |path| path.display().to_string(),
            )
        };
        write!(
            f,
            "CLASSIC Data not found. Run classic-iced from the CLASSIC installation folder, or \
             place it next to the CLASSIC Data folder.\n\nExecutable folder: {}\nWorking directory: {}",
            describe(&self.executable_dir),
            describe(&self.working_dir)
        )
    }
}

impl std::error::Error for InstallationRootNotFound {}

/// Locates the CLASSIC Installation Root using `classic-config-core`'s shared search order.
pub fn locate_installation_root() -> Result<PathBuf, InstallationRootNotFound> {
    let executable_dir = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf));
    let working_dir = std::env::current_dir().ok();

    classic_config_core::locate_installation_root(executable_dir.as_deref(), working_dir.as_deref())
        .ok_or(InstallationRootNotFound {
            executable_dir,
            working_dir,
        })
}

/// Runs ADR-0016 single-pass interactive startup (Silent Startup Migration before Silent Startup
/// Bootstrap) and returns the resulting `UserSettings` snapshot.
///
/// Non-`NotRequired` outcomes, failures, and conflicts are logged via `tracing` only — never
/// surfaced as startup modals or bottom status-bar messages.
pub fn prepare_startup_settings(classic_root: &Path) -> UserSettings {
    let outcome = prepare_interactive_startup(classic_root);
    log_automatic_migration(&outcome.migration);
    log_automatic_bootstrap(&outcome.bootstrap);
    outcome.settings
}

fn log_automatic_migration(outcome: &AutomaticMigrationOutcome) {
    match outcome {
        AutomaticMigrationOutcome::NotRequired => {}
        AutomaticMigrationOutcome::Applied(_) => {
            tracing::info!("Silent Startup Migration migrated User Settings to canonical layout");
        }
        AutomaticMigrationOutcome::Unavailable(diagnostics) => {
            tracing::warn!(
                count = diagnostics.len(),
                "Silent Startup Migration unavailable; continuing read-only"
            );
        }
        AutomaticMigrationOutcome::Conflict { .. } => {
            tracing::warn!(
                "Silent Startup Migration observed a concurrent update; opening latest User Settings"
            );
        }
        AutomaticMigrationOutcome::Failed(error) => {
            tracing::warn!(error = %error, "Silent Startup Migration failed; continuing read-only");
        }
    }
}

fn log_automatic_bootstrap(outcome: &AutomaticBootstrapOutcome) {
    match outcome {
        AutomaticBootstrapOutcome::NotRequired => {}
        AutomaticBootstrapOutcome::Bootstrapped { .. } => {
            tracing::info!("Silent Startup Bootstrap created canonical CLASSIC Settings.yaml");
        }
        AutomaticBootstrapOutcome::Conflict { .. } => {
            tracing::warn!(
                "Silent Startup Bootstrap observed concurrent creation; opening latest User Settings"
            );
        }
        AutomaticBootstrapOutcome::Failed(error) => {
            tracing::warn!(
                error = %error,
                "Silent Startup Bootstrap failed; continuing with in-memory published defaults"
            );
        }
    }
}

#[cfg(test)]
#[path = "startup_tests.rs"]
mod tests;
