#include "app_update.h"
#include "user_settings_action.h"

#include "rust/cxx.h"

#include "classic_cxx_bridge/message.h"
#include "classic_cxx_bridge/runtime.h"
#include "classic_cxx_bridge/settings.h"
#include "classic_cxx_bridge/update.h"

#include <fmt/core.h>

#include <string>
#include <string_view>

namespace {

// Frozen `AppUpdateOutcome` Vocabulary Tokens projected by `classic::update::check_app_updates`.
constexpr std::string_view kOutcomeUpToDate = "up_to_date";
constexpr std::string_view kOutcomeUpdateAvailable = "update_available";
constexpr std::string_view kOutcomeDeprecatedClient = "deprecated_client";
constexpr std::string_view kOutcomeNotPublished = "not_published";
constexpr std::string_view kOutcomeUnknown = "unknown";
constexpr std::string_view kOutcomeFailed = "failed";

bool is_benign_app_update_outcome(std::string_view outcome) {
    return outcome == kOutcomeUpToDate || outcome == kOutcomeUpdateAvailable ||
           outcome == kOutcomeDeprecatedClient || outcome == kOutcomeNotPublished;
}

bool is_known_failing_app_update_outcome(std::string_view outcome) {
    return outcome == kOutcomeUnknown || outcome == kOutcomeFailed;
}

/// Open the typed Rust group and enforce its already safety-adjusted policy.
///
/// The Installation Root is passed explicitly to the Rust-owned User Settings module, so C++
/// never interprets User Settings itself. Returns `false` before the runtime, cache, or network
/// notification pipeline is touched when Rust disables the check or applies a degraded fallback.
bool update_check_enabled_for_root(const std::string& classic_root) {
    const auto preferences =
        classic::settings::user_settings_open_update_preferences(classic_root);

    for (const auto& diagnostic : preferences.diagnostics) {
        fmt::print(
            stderr,
            "User Settings warning [{}]: {}\n",
            std::string(diagnostic.code),
            std::string(diagnostic.message));
    }

    if (!preferences.update_check_enabled) {
        fmt::print(
            "App update check is disabled by User Settings "
            "(source={}, classification={}, origin={}).\n",
            std::string(preferences.source_location), std::string(preferences.classification),
            std::string(preferences.update_check_origin));
        return false;
    }

    return true;
}

void write_presentation_lines(const std::vector<CliAppUpdateLine>& lines) {
    for (const auto& line : lines) {
        fmt::print(line.error ? stderr : stdout, "{}\n", line.text);
    }
}

bool init_runtime_for_app_update() {
    try {
        classic::message::init_logging();
        classic::runtime::init_runtime();
        return true;
    } catch (const rust::Error& e) {
        fmt::print(stderr, "Fatal: failed to initialize runtime: {}\n", std::string(e.what()));
        return false;
    }
}

} // namespace

CliAppUpdatePresentation present_app_update_check(const classic::update::AppUpdateCheckDto& check) {
    const std::string outcome(check.outcome);
    const std::string headline(check.headline);
    const bool benign = is_benign_app_update_outcome(outcome);
    const bool known_failure = is_known_failing_app_update_outcome(outcome);
    const bool to_stderr = !benign;

    CliAppUpdatePresentation presentation{};
    presentation.exit_code = benign ? 0 : 1;

    if (!headline.empty()) {
        presentation.lines.push_back({to_stderr, headline});
    } else if (!benign && !known_failure) {
        presentation.lines.push_back({true, fmt::format("Unrecognized app update outcome: {}", outcome)});
    }

    for (const auto& detail : check.detail_lines) {
        const std::string text(detail);
        if (!text.empty()) {
            presentation.lines.push_back({to_stderr, text});
        }
    }

    if (benign && check.is_actionable) {
        const std::string cta(check.cta_url);
        if (!cta.empty()) {
            presentation.lines.push_back({false, fmt::format("See: {}", cta)});
        }
    }

    return presentation;
}

int run_check_app_update(const CliArgs& args) {
    return run_check_app_update(args, current_cli_process_location());
}

int run_check_app_update(const CliArgs& /*args*/, const CliProcessLocation& location) {
    // No Installation Root means no User Settings to honor. That is a failed run, not a
    // policy-disabled check, so it exits non-zero before any settings, runtime or network work.
    const auto classic_root = require_cli_installation_root(location);
    if (!classic_root) {
        return kCliInstallationRootNotFoundExitCode;
    }
    migrate_user_settings_silently(*classic_root);

    if (!update_check_enabled_for_root(*classic_root)) {
        return 0;
    }

    if (!init_runtime_for_app_update()) {
        return 2;
    }

    // `CLASSIC_CLI_VERSION` is injected by CMake from CLASSIC_Info.version
    // in `CLASSIC Data/databases/CLASSIC Main.yaml` (see classic-cli/
    // CMakeLists.txt). That YAML field is the documented single source of
    // truth for the application version — the Qt GUI reads the same field
    // at startup and feeds it to this same `check_app_updates` bridge
    // entry point. To bump the CLI's reported installed version, edit the
    // YAML; the CMake build picks up the new value at configure time and
    // fails if the CMake `project(... VERSION ...)` ever drifts from it.
#ifndef CLASSIC_CLI_VERSION
#error "CLASSIC_CLI_VERSION must be defined by the build system (see CMakeLists.txt)"
#endif
    const std::string current_version = CLASSIC_CLI_VERSION;

    int exit_code = 1;
    try {
        const auto check =
            classic::update::check_app_updates(rust::Str(current_version.c_str(), current_version.size()));
        const auto presentation = present_app_update_check(check);
        write_presentation_lines(presentation.lines);
        exit_code = presentation.exit_code;
    } catch (const rust::Error& e) {
        fmt::print(stderr, "App update check failed: {}\n", std::string(e.what()));
        exit_code = 1;
    } catch (const std::exception& e) {
        fmt::print(stderr, "App update check failed: {}\n", e.what());
        exit_code = 1;
    }

    classic::runtime::shutdown_runtime();
    return exit_code;
}
