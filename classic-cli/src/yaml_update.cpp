#include "yaml_update.h"
#include "user_settings_action.h"

#include "rust/cxx.h"

#include "classic_cxx_bridge/message.h"
#include "classic_cxx_bridge/runtime.h"
#include "classic_cxx_bridge/settings.h"
#include "classic_cxx_bridge/update.h"

#include <fmt/core.h>

#include <iostream>
#include <string>
#include <string_view>

// Channel coordinates, accepted schema ranges, shippable file list, and
// Display Content prose are owned by the first-party YAML Data Update Channel
// in Rust (`classic-update-core`). The CLI branches strictly on frozen
// Vocabulary Tokens and applies plain terminal Display Layout.

namespace {

// Frozen `YamlCheckOutcome` Vocabulary Tokens.
constexpr std::string_view kYamlCheckDisabled = "disabled";
constexpr std::string_view kYamlCheckUpToDate = "up_to_date";
constexpr std::string_view kYamlCheckUpdateAvailable = "update_available";
constexpr std::string_view kYamlCheckUnknown = "unknown";
constexpr std::string_view kYamlCheckFailed = "failed";

// Frozen `YamlApplyOutcome` Vocabulary Tokens.
constexpr std::string_view kYamlApplyInstalled = "installed";
constexpr std::string_view kYamlApplyPartialFailure = "partial_failure";
constexpr std::string_view kYamlApplyFailed = "failed";
constexpr std::string_view kYamlApplyNoChanges = "no_changes";
constexpr std::string_view kYamlApplyDisabled = "disabled";
constexpr std::string_view kYamlApplyStaleApproval = "stale_approval";

// Frozen `YamlRollbackOutcome` Vocabulary Tokens.
constexpr std::string_view kYamlRollbackRolledBack = "rolled_back";
constexpr std::string_view kYamlRollbackPartialFailure = "partial_failure";
constexpr std::string_view kYamlRollbackNoPreviousVersion = "no_previous_version";
constexpr std::string_view kYamlRollbackFailed = "failed";

bool is_benign_yaml_check_outcome(std::string_view outcome) {
    return outcome == kYamlCheckDisabled || outcome == kYamlCheckUpToDate ||
           outcome == kYamlCheckUpdateAvailable;
}

bool is_known_failing_yaml_check_outcome(std::string_view outcome) {
    return outcome == kYamlCheckUnknown || outcome == kYamlCheckFailed;
}

bool is_successful_yaml_apply_outcome(std::string_view outcome) {
    return outcome == kYamlApplyInstalled || outcome == kYamlApplyNoChanges;
}

bool is_known_failing_yaml_apply_outcome(std::string_view outcome) {
    return outcome == kYamlApplyPartialFailure || outcome == kYamlApplyFailed ||
           outcome == kYamlApplyDisabled || outcome == kYamlApplyStaleApproval;
}

bool is_successful_yaml_rollback_outcome(std::string_view outcome) {
    return outcome == kYamlRollbackRolledBack || outcome == kYamlRollbackNoPreviousVersion;
}

bool is_known_failing_yaml_rollback_outcome(std::string_view outcome) {
    return outcome == kYamlRollbackPartialFailure || outcome == kYamlRollbackFailed;
}

/// Opens the typed update-policy snapshot and surfaces any read or migration diagnostics.
bool read_update_check_setting(const std::string& classic_root) {
    const auto preferences = classic::settings::user_settings_open_update_preferences(classic_root);
    for (const auto& diagnostic : preferences.diagnostics) {
        fmt::print(stderr, "User Settings warning [{}]: {}\n", std::string(diagnostic.code),
                   std::string(diagnostic.message));
    }
    if (std::string(preferences.commit_eligibility) == "requires_migration") {
        fmt::print(stderr,
                   "User Settings notice: this {} document could not be migrated automatically, so "
                   "updates cannot be committed; the YAML Data command is using its typed read-only policy.\n",
                   std::string(preferences.classification));
    }
    return preferences.update_check_enabled;
}

// ── Runtime / logging bootstrap ───────────────────────────────────────

bool init_runtime_for_yaml_update() {
    try {
        classic::message::init_logging();
        classic::runtime::init_runtime();
        return true;
    } catch (const rust::Error& e) {
        fmt::print(stderr, "Fatal: failed to initialize runtime: {}\n", std::string(e.what()));
        return false;
    }
}

bool init_logging_for_yaml_rollback() {
    try {
        classic::message::init_logging();
        return true;
    } catch (const rust::Error& e) {
        fmt::print(stderr, "Fatal: failed to initialize logging: {}\n", std::string(e.what()));
        return false;
    }
}

void write_yaml_presentation_lines(const std::vector<CliYamlUpdateLine>& lines) {
    for (const auto& line : lines) {
        fmt::print(line.error ? stderr : stdout, "{}\n", line.text);
    }
}

} // namespace

// ── Display Content projection ────────────────────────────────────────

CliYamlUpdatePresentation present_yaml_data_check(const classic::update::YamlDataCheckDto& check) {
    const std::string outcome(check.outcome);
    const std::string headline(check.headline);
    const bool benign = is_benign_yaml_check_outcome(outcome);
    const bool known_failure = is_known_failing_yaml_check_outcome(outcome);
    const bool to_stderr = !benign;

    CliYamlUpdatePresentation presentation{};
    presentation.exit_code = benign ? 0 : 1;

    if (!headline.empty()) {
        presentation.lines.push_back({to_stderr, headline});
    } else if (!benign && !known_failure) {
        presentation.lines.push_back({true, fmt::format("Unrecognized YAML Data check outcome: {}", outcome)});
    }

    for (const auto& detail : check.detail_lines) {
        const std::string text(detail);
        if (!text.empty()) {
            presentation.lines.push_back({to_stderr, text});
        }
    }

    for (const auto& file : check.compatible_files) {
        const std::string text(file);
        if (!text.empty()) {
            presentation.lines.push_back({to_stderr, fmt::format("  - {}", text)});
        }
    }

    for (const auto& file : check.incompatible_files) {
        const std::string text(file);
        if (!text.empty()) {
            presentation.lines.push_back({to_stderr, fmt::format("  - {}", text)});
        }
    }

    const std::string upgrade_notice(check.upgrade_notice);
    if (!upgrade_notice.empty()) {
        presentation.lines.push_back({to_stderr, upgrade_notice});
    }

    return presentation;
}

int yaml_apply_precheck_exit_code(const classic::update::YamlDataCheckDto& check) {
    return (std::string(check.outcome) == kYamlCheckUpToDate) ? 0 : 1;
}

bool confirm_yaml_apply_prompt(const classic::update::YamlOperationConfirmationDto& confirmation,
                               std::istream& input, std::ostream& output) {
    const std::string title(confirmation.title);
    const std::string summary(confirmation.summary);

    if (!title.empty()) {
        output << '\n' << title << '\n';
    }
    if (!summary.empty()) {
        output << summary << '\n';
    }
    for (const auto& detail : confirmation.detail_lines) {
        const std::string text(detail);
        if (!text.empty()) {
            output << "  " << text << '\n';
        }
    }

    output << "[y/N]: " << std::flush;
    std::string answer;
    if (!std::getline(input, answer)) {
        return false;
    }
    return !answer.empty() && (answer[0] == 'y' || answer[0] == 'Y');
}

CliYamlUpdatePresentation present_yaml_data_apply(const classic::update::YamlDataApplyDto& apply) {
    const std::string outcome(apply.outcome);
    const std::string headline(apply.headline);
    const bool succeeded = is_successful_yaml_apply_outcome(outcome);
    const bool known_failure = is_known_failing_yaml_apply_outcome(outcome);
    const bool to_stderr = !succeeded;

    CliYamlUpdatePresentation presentation{};
    presentation.exit_code = succeeded ? 0 : 1;

    if (!headline.empty()) {
        presentation.lines.push_back({to_stderr, headline});
    } else if (!succeeded && !known_failure) {
        presentation.lines.push_back({true, fmt::format("Unrecognized YAML Data apply outcome: {}", outcome)});
    }

    for (const auto& detail : apply.detail_lines) {
        const std::string text(detail);
        if (!text.empty()) {
            presentation.lines.push_back({to_stderr, text});
        }
    }

    for (const auto& installed : apply.installed_lines) {
        const std::string text(installed);
        if (!text.empty()) {
            presentation.lines.push_back({false, fmt::format("  - {}", text)});
        }
    }

    for (const auto& failed : apply.failed_lines) {
        const std::string text(failed);
        if (!text.empty()) {
            presentation.lines.push_back({true, fmt::format("  - {}", text)});
        }
    }

    return presentation;
}

CliYamlUpdatePresentation present_yaml_data_rollback(const classic::update::YamlDataRollbackDto& rollback) {
    const std::string outcome(rollback.outcome);
    const std::string headline(rollback.headline);
    const bool succeeded = is_successful_yaml_rollback_outcome(outcome);
    const bool known_failure = is_known_failing_yaml_rollback_outcome(outcome);
    const bool to_stderr = !succeeded;

    CliYamlUpdatePresentation presentation{};
    presentation.exit_code = succeeded ? 0 : 1;

    if (!headline.empty()) {
        presentation.lines.push_back({to_stderr, headline});
    } else if (!succeeded && !known_failure) {
        presentation.lines.push_back({true, fmt::format("Unrecognized YAML Data rollback outcome: {}", outcome)});
    }

    for (const auto& detail : rollback.detail_lines) {
        const std::string text(detail);
        if (!text.empty()) {
            presentation.lines.push_back({to_stderr, text});
        }
    }

    return presentation;
}

// ── Public entry points ───────────────────────────────────────────────

int run_check_yaml_updates(const CliArgs& args) {
    return run_check_yaml_updates(args, current_cli_process_location());
}

int run_check_yaml_updates(const CliArgs& /*args*/, const CliProcessLocation& location) {
    // Locate first: with no Installation Root there are no User Settings to read and no installed
    // YAML Data to compare, so the command stops before the runtime or network is touched.
    const auto installation_root = require_cli_installation_root(location);
    if (!installation_root) {
        return kCliInstallationRootNotFoundExitCode;
    }
    migrate_user_settings_silently(*installation_root);

    if (!init_runtime_for_yaml_update()) {
        return 2;
    }

    const bool enabled = read_update_check_setting(*installation_root);

    int exit_code = 1;
    try {
        const auto check = classic::update::check_yaml_data_updates(
            rust::Str(installation_root->c_str(), installation_root->size()), enabled);
        const auto presentation = present_yaml_data_check(check);
        write_yaml_presentation_lines(presentation.lines);
        exit_code = presentation.exit_code;
    } catch (const rust::Error& e) {
        fmt::print(stderr, "Data update check failed: {}\n", std::string(e.what()));
        exit_code = 1;
    } catch (const std::exception& e) {
        fmt::print(stderr, "Data update check failed: {}\n", e.what());
        exit_code = 1;
    }

    classic::runtime::shutdown_runtime();
    return exit_code;
}

int run_apply_yaml_updates(const CliArgs& args) {
    return run_apply_yaml_updates(args, current_cli_process_location());
}

int run_apply_yaml_updates(const CliArgs& /*args*/, const CliProcessLocation& location) {
    // Same ordering as the check: no Installation Root, no runtime, no download, no install.
    const auto installation_root = require_cli_installation_root(location);
    if (!installation_root) {
        return kCliInstallationRootNotFoundExitCode;
    }
    migrate_user_settings_silently(*installation_root);

    if (!init_runtime_for_yaml_update()) {
        return 2;
    }

    const bool enabled = read_update_check_setting(*installation_root);

    int exit_code = 1;
    try {
        const rust::Str root_str(installation_root->c_str(), installation_root->size());

        // Step 1: check (gated by enabled) with explicit Installation Root.
        const auto check = classic::update::check_yaml_data_updates(root_str, enabled);
        const auto check_presentation = present_yaml_data_check(check);
        write_yaml_presentation_lines(check_presentation.lines);

        if (!check.can_apply) {
            classic::runtime::shutdown_runtime();
            return yaml_apply_precheck_exit_code(check);
        }

        // Step 2: confirm with the user using core-owned confirmation Display Content.
        if (!confirm_yaml_apply_prompt(check.apply_confirmation, std::cin, std::cout)) {
            classic::runtime::shutdown_runtime();
            return 1;
        }

        // Step 3: apply the review-bound approval captured from check with explicit Installation Root.
        const auto apply = classic::update::apply_yaml_data_updates(root_str, enabled, check.approval);
        const auto apply_presentation = present_yaml_data_apply(apply);
        write_yaml_presentation_lines(apply_presentation.lines);
        exit_code = apply_presentation.exit_code;
    } catch (const rust::Error& e) {
        fmt::print(stderr, "Apply failed: {}\n", std::string(e.what()));
        exit_code = 1;
    } catch (const std::exception& e) {
        fmt::print(stderr, "Apply failed: {}\n", e.what());
        exit_code = 1;
    }

    classic::runtime::shutdown_runtime();
    return exit_code;
}

int run_rollback_yaml_updates(const CliArgs& /*args*/) {
    // Rollback is synchronous and local-only in Rust; logging alone suffices.
    if (!init_logging_for_yaml_rollback()) {
        return 2;
    }

    try {
        const auto rollback = classic::update::rollback_yaml_data_updates();
        const auto presentation = present_yaml_data_rollback(rollback);
        write_yaml_presentation_lines(presentation.lines);
        return presentation.exit_code;
    } catch (const rust::Error& e) {
        fmt::print(stderr, "Rollback failed: {}\n", std::string(e.what()));
        return 1;
    } catch (const std::exception& e) {
        fmt::print(stderr, "Rollback failed: {}\n", e.what());
        return 1;
    }
}
