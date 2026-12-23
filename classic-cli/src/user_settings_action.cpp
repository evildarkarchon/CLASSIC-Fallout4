#include "user_settings_action.h"

#include "rust/cxx.h"

#include "classic_cxx_bridge/settings.h"

#include <fmt/core.h>
#include <string>

namespace {

std::string to_std_string(const rust::String& value) {
    return std::string(value.data(), value.size());
}

} // namespace

/// Delegates the whole transition to Rust; only Warning log entries are printed to stderr
/// (preserving ADR-0011 silent output when migration is NotRequired or Applied).
void migrate_user_settings_silently(const std::string& classic_root) {
    const auto outcome = classic::settings::user_settings_migrate_if_required(classic_root);
    for (const auto& entry : outcome.log_entries) {
        if (to_std_string(entry.level) == "warning") {
            fmt::print(stderr, "{}\n", to_std_string(entry.message));
        }
    }
}

/// Persists the destination through one atomic Rust current-document commit.
bool persist_unsolved_logs_destination_option(const CliArgs& args, const std::string& classic_root) {
    if (args.unsolved_logs_destination.empty() && !args.reset_unsolved_logs_destination) {
        return true;
    }

    classic::settings::UserSettingsUpdateDto update{};
    update.has_unsolved_logs_destination = true;
    update.has_unsolved_logs_destination_value = !args.reset_unsolved_logs_destination;
    update.unsolved_logs_destination = args.unsolved_logs_destination;

    classic::settings::UserSettingsCommitResultDto result{};
    try {
        result = classic::settings::user_settings_commit_current(classic_root, update);
    } catch (const rust::Error& error) {
        fmt::print(stderr, "Error: could not commit Unsolved Logs Destination: {}\n", std::string(error.what()));
        return false;
    }
    const std::string status(result.status);
    if (status == "committed") {
        return true;
    }
    if (status == "conflict") {
        fmt::print(stderr,
                   "Error: User Settings changed while the Unsolved Logs Destination update "
                   "was being committed (expected {}, found {}). Retry the command.\n",
                   std::string(result.expected_revision), std::string(result.actual_revision));
        return false;
    }
    if (status == "rejected") {
        for (const auto& diagnostic : result.diagnostics) {
            fmt::print(stderr, "Error: User Settings update rejected [{}] {}: {}\n", std::string(diagnostic.code),
                       std::string(diagnostic.field_path), std::string(diagnostic.message));
        }
        return false;
    }

    fmt::print(stderr, "Error: unexpected User Settings commit status: {}\n", status);
    return false;
}
