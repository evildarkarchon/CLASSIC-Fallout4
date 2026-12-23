#include "cli_args.h"

#include "classic_cxx_bridge/settings.h"

#include <CLI/CLI.hpp>
#include <cstdlib>
#include <fmt/core.h>
#include <sstream>
#include <string>
#include <utility>
#include <vector>

CliParseResult try_parse_args(int argc, char* argv[]) {
    CliParseResult result;
    CliArgs& args = result.args;

    const auto metadata = classic::settings::user_settings_validation_metadata();

    std::vector<std::string> game_version_tokens;
    game_version_tokens.reserve(metadata.game_version_options.size() + 1);
    std::string game_version_help_choices;
    std::string default_game_version = "auto";
    if (!metadata.game_version_options.empty()) {
        default_game_version = std::string(metadata.game_version_options[0].token);
    }
    for (const auto& option : metadata.game_version_options) {
        const std::string token(option.token);
        game_version_tokens.push_back(token);
        if (!game_version_help_choices.empty()) {
            game_version_help_choices += ", ";
        }
        game_version_help_choices += token;
        if (token == "AnniversaryEdition") {
            // Preserve the CLI `--game-version AE` shorthand without rewriting it in C++;
            // Rust's `GameVersionSelection::parse` owns alias normalization.
            game_version_tokens.emplace_back("AE");
            game_version_help_choices += "/AE";
        }
    }
    args.game_version = default_game_version;

    const CLI::Validator absolute_user_path_validator(
        [](const std::string& path) -> std::string {
            if (path.empty() || classic::settings::user_settings_is_absolute_path(path)) {
                return {};
            }
            return "Error: --unsolved-logs-destination must be an absolute path.";
        },
        "ABSOLUTE_PATH", "AbsoluteUserPath");

    CLI::App app{"CLASSIC - Crash Log Auto Scanner & Setup Integrity Checker"};

    // Only Fallout 4 is offered here. `CLASSIC Data/databases/` ships no
    // `CLASSIC Skyrim.yaml`, and config core's game -> data-role mapping answers
    // `UnsupportedGame` for Skyrim and Starfield, so advertising Skyrim let the CLI
    // accept a mode that could only fail later during Installed YAML Data intake.
    // Reject it at parse time instead, where the message is actionable.
    auto* game_option = app.add_option("--game", args.game, "Game to scan (Fallout4)")
                            ->default_val("Fallout4")
                            ->check(CLI::IsMember({"Fallout4"}));

    auto* game_version_option =
        app.add_option("--game-version", args.game_version,
                       fmt::format("Game version mode ({})", game_version_help_choices))
            ->default_val(default_game_version)
            ->check(CLI::IsMember(game_version_tokens));
    app.add_flag("--fcx-mode", args.fcx_mode, "Enable FCX local file checks and enhanced analysis");
    app.add_flag("--show-fid-values", args.show_fid_values, "Show FormID database values");
    app.add_flag("--simplify-logs", args.simplify_logs, "Remove specified strings from logs");

    app.add_option("--scan-path", args.scan_path, "Custom crash log directory");
    app.add_option("--unsolved-logs-destination", args.unsolved_logs_destination,
                   "Persist an absolute folder for Unsolved Logs relocation")
        ->check(absolute_user_path_validator);
    app.add_flag("--reset-unsolved-logs-destination", args.reset_unsolved_logs_destination,
                 "Reset Unsolved Logs relocation to the canonical CLASSIC backup folder");

    auto* max_concurrent_option =
        app.add_option("--max-concurrent", args.max_concurrent,
                       fmt::format("Max parallel scans (0=auto, 1-{}; Rust selects the effective "
                                   "concurrency for discovered work)",
                                   metadata.max_concurrent_scans_max))
            ->default_val(0u)
            ->check(CLI::Range(0u, metadata.max_concurrent_scans_max));

    app.add_flag("--version", args.version_flag, "Print version and exit");

    app.add_flag("--check-yaml-updates", args.check_yaml_updates,
                 "Check for CLASSIC data-file updates and print the result (no install)");
    app.add_flag("--apply-yaml-updates", args.apply_yaml_updates,
                 "Prompt for and apply any available CLASSIC data-file updates");
    app.add_flag("--rollback-yaml-updates", args.rollback_yaml_updates,
                 "Roll back installed CLASSIC data files to their previous cached generation");
    app.add_flag("--check-app-update", args.check_app_update,
                 "Check the CLASSIC app-update notification manifest and print the result");

    app.add_option("input_paths", args.input_paths, "Crash log files or directories to scan (targeted mode)");

    try {
        app.parse(argc, argv);
    } catch (const CLI::ParseError& e) {
        std::ostringstream out;
        std::ostringstream err;
        result.exit_code = app.exit(e, out, err);
        result.stdout_text = out.str();
        result.stderr_text = err.str();
        return result;
    }

    if (!args.input_paths.empty() && !args.scan_path.empty()) {
        result.exit_code = 1;
        result.stderr_text = "Error: cannot combine --scan-path with positional input paths.\n"
                             "Use --scan-path OR positional paths, not both.\n";
        return result;
    }

    if (!args.unsolved_logs_destination.empty() && args.reset_unsolved_logs_destination) {
        result.exit_code = 1;
        result.stderr_text = "Error: cannot combine --unsolved-logs-destination with "
                             "--reset-unsolved-logs-destination.\n";
        return result;
    }

    // CLI11 applies default values before returning, so retain presence separately
    // to distinguish an explicit override from a value that should come from User Settings.
    args.game_was_explicit = game_option->count() > 0;
    args.game_version_was_explicit = game_version_option->count() > 0;
    args.max_concurrent_was_explicit = max_concurrent_option->count() > 0;

    result.ok = true;
    return result;
}

CliArgs parse_args(int argc, char* argv[]) {
    CliParseResult result = try_parse_args(argc, argv);
    if (!result.ok) {
        if (!result.stdout_text.empty()) {
            fmt::print(stdout, "{}", result.stdout_text);
        }
        if (!result.stderr_text.empty()) {
            fmt::print(stderr, "{}", result.stderr_text);
        }
        std::exit(result.exit_code);
    }
    return std::move(result.args);
}
