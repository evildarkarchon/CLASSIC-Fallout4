#pragma once

#include "cli_args.h"
#include "installation_root.h"

#include "classic_cxx_bridge/update.h"

#include <string>
#include <vector>

/// One line of native CLI output rendered from an `AppUpdateCheckDto`.
struct CliAppUpdateLine {
    bool error = false;
    std::string text;
};

/// Rendered CLI presentation and process exit code for one `AppUpdateCheckDto`.
struct CliAppUpdatePresentation {
    int exit_code = 0;
    std::vector<CliAppUpdateLine> lines;
};

/// Projects a Rust-owned `AppUpdateCheckDto` onto verbatim CLI output lines and exit code.
///
/// Branches strictly on frozen `outcome` Vocabulary Tokens (`up_to_date`, `update_available`,
/// `deprecated_client`, `not_published` -> exit 0 to stdout; `unknown`, `failed`, or any
/// unrecognized token -> exit 1 to stderr) and renders `headline`, `detail_lines`, and
/// `See: <cta_url>` (when `is_actionable && !cta_url.empty()`) verbatim.
CliAppUpdatePresentation present_app_update_check(const classic::update::AppUpdateCheckDto& check);

/// CLI handler for the first-party App Update Notification channel check.
///
/// Dispatched from main.cpp when `--check-app-update` is supplied. It first
/// locates the Installation Root through Config's shared locator (stopping with
/// "CLASSIC Data not found" when there is none), then opens typed Update
/// Preferences from that root through `classic-user-settings-core`; a disabled
/// or untrusted preference returns before runtime initialization or network
/// access. Allowed checks call `classic::update::check_app_updates`, which wraps
/// the payload-free Pages-first + Releases-fallback channel in
/// `business-logic/classic-update-core`.
///
/// Returns:
///   0 = success or policy-disabled (`up_to_date`, `update_available`,
///       `deprecated_client`, or `not_published`)
///   1 = inconclusive or failed (`unknown`, `failed`, or unrecognized outcome)
///   2 = fatal (no Installation Root, or runtime init failed)
int run_check_app_update(const CliArgs& args);

/// Runs the app-update check with the Installation Root search starting from `location`.
///
/// `run_check_app_update(args)` passes this process's own location; tests pass theirs.
int run_check_app_update(const CliArgs& args, const CliProcessLocation& location);
