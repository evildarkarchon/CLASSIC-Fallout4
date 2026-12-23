//! Thin desktop binary entrypoint for `classic-iced`.
//!
//! Startup sequence:
//! 1. Handle `--version`/`-V` and `--help`/`-h` CLI probes before acquiring locks or starting GUI.
//! 2. Initialize `tracing-subscriber` + `tracing-log` + `tracing_appender::non_blocking` with
//!    `.prev.log` startup rotation under `%LOCALAPPDATA%\classic\classic-iced\data`.
//! 3. Enforce single-instance per Windows user via `File::try_lock()`; on duplicate launch,
//!    signal the primary instance over its per-user Windows named pipe and exit `0` silently
//!    (falling back to a native `rfd::MessageDialog` only if signaling fails).
//! 4. Locate `Installation Root` (fatal `rfd::MessageDialog` + exit `1` if missing).
//! 5. Run ADR-0016 single-pass `prepare_interactive_startup` silently (migration before bootstrap)
//!    and launch `iced::daemon` on [`SharedTokioExecutor`].

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![deny(unsafe_code)]

use std::process::ExitCode;

use classic_iced::app::App;
use classic_iced::assets;
use classic_iced::executor::SharedTokioExecutor;
use classic_iced::single_instance::{self, AcquireOutcome};
use classic_iced::startup;
use classic_iced::theme;

fn main() -> ExitCode {
    if let Some(probe) = startup::parse_cli_probe(std::env::args().skip(1)) {
        println!("{}", startup::format_cli_probe_output(probe));
        return ExitCode::SUCCESS;
    }

    let data_dir = single_instance::local_data_dir();
    let log_guard = data_dir.as_deref().and_then(startup::init_logging);

    let (instance_guard, focus_pipe_name) = match single_instance::default_lock_path() {
        Some(lock_path) => match single_instance::acquire_at(&lock_path) {
            Ok(AcquireOutcome::Primary(guard)) => {
                let pipe = guard.pipe_name().to_string();
                (Some(guard), Some(pipe))
            }
            Ok(AcquireOutcome::AlreadyRunning { pipe_name, .. }) => {
                match single_instance::signal_primary_focus(&pipe_name) {
                    Ok(()) => {
                        tracing::info!(
                            pipe = %pipe_name,
                            "Another classic-iced instance is running; signaled it to focus and exiting"
                        );
                    }
                    Err(err) => {
                        tracing::warn!(
                            pipe = %pipe_name,
                            error = %err,
                            "Another classic-iced instance is running and focus signaling failed"
                        );
                        rfd::MessageDialog::new()
                            .set_title("CLASSIC")
                            .set_description("CLASSIC is already running.")
                            .set_level(rfd::MessageLevel::Info)
                            .set_buttons(rfd::MessageButtons::Ok)
                            .show();
                    }
                }
                drop(log_guard);
                return ExitCode::SUCCESS;
            }
            Err(err) => {
                tracing::warn!(
                    path = %lock_path.display(),
                    error = %err,
                    "Could not acquire single-instance lock; continuing without lock protection"
                );
                (None, None)
            }
        },
        None => (None, None),
    };

    let classic_root = match startup::locate_installation_root() {
        Ok(root) => root,
        Err(not_found) => {
            let message = startup::format_installation_root_not_found(&not_found);
            tracing::error!("{message}");
            drop(log_guard);
            drop(instance_guard);
            rfd::MessageDialog::new()
                .set_title("CLASSIC — Installation Root Not Found")
                .set_description(message)
                .set_level(rfd::MessageLevel::Error)
                .set_buttons(rfd::MessageButtons::Ok)
                .show();
            return ExitCode::FAILURE;
        }
    };

    let settings = startup::prepare_startup_settings(&classic_root);

    let mut daemon = iced::daemon(
        move || {
            App::boot(
                classic_root.clone(),
                settings.clone(),
                focus_pipe_name.clone(),
            )
        },
        App::update,
        App::view,
    )
    .executor::<SharedTokioExecutor>()
    .title(App::title)
    .theme(App::theme)
    .subscription(App::subscription)
    .default_font(theme::INTER);

    for font_bytes in assets::bundled_fonts() {
        daemon = daemon.font(font_bytes);
    }

    let run_result = daemon.run();
    drop(instance_guard);

    match run_result {
        Ok(()) => {
            drop(log_guard);
            ExitCode::SUCCESS
        }
        Err(err) => {
            tracing::error!(error = %err, "Iced daemon terminated with an error");
            drop(log_guard);
            ExitCode::FAILURE
        }
    }
}
