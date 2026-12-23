// SPDX-License-Identifier: MIT
//
// Catch2 bridge tests for how the native CLI launches a Crash Log Scan Run.
//
// Which saved value wins, how the game-differs rule withholds values, and how degraded User
// Settings fall back to defaults are Crash Log Scan Launch rules, pinned by `classic-scanlog-core`
// launch tests. What stays the CLI's is mapping each documented flag onto a per-run override,
// saving the Unsolved Logs Destination before the launch, and showing the launch's Rust-rendered
// diagnostics. These tests pin exactly that.

#include <catch2/catch_test_macros.hpp>

#include "../src/scan_run_cli.h"

#include "classic_cxx_bridge/scanner.h"
#include "classic_cxx_bridge/settings.h"

#include <chrono>
#include <filesystem>
#include <fstream>
#include <iterator>
#include <string>
#include <system_error>
#include <vector>

namespace {

namespace fs = std::filesystem;
namespace scanner = classic::scanner;

/// Owns one isolated Installation Root (or unrelated folder) for a single test.
class TemporaryDirectory final {
public:
    /// Creates a unique directory beneath the platform temporary directory.
    explicit TemporaryDirectory(const std::string& prefix) {
        const auto suffix = std::to_string(std::chrono::steady_clock::now().time_since_epoch().count());
        path_ = fs::temp_directory_path() / (prefix + "-" + suffix);
        fs::create_directories(path_);
    }

    /// Removes the directory without letting cleanup failures replace a test outcome.
    ~TemporaryDirectory() {
        std::error_code error;
        fs::remove_all(path_, error);
    }

    TemporaryDirectory(const TemporaryDirectory&) = delete;
    TemporaryDirectory& operator=(const TemporaryDirectory&) = delete;

    /// Returns the directory retained for this test's lifetime.
    [[nodiscard]] const fs::path& path() const noexcept { return path_; }

private:
    fs::path path_;
};

/// Restores the process working directory after a test deliberately runs from elsewhere.
class ScopedCurrentPath final {
public:
    /// Switches the working directory to `path` for this scope.
    explicit ScopedCurrentPath(const fs::path& path)
        : previous_(fs::current_path()) {
        fs::current_path(path);
    }

    /// Returns to the previous working directory, ignoring a failure during unwinding.
    ~ScopedCurrentPath() {
        std::error_code error;
        fs::current_path(previous_, error);
    }

    ScopedCurrentPath(const ScopedCurrentPath&) = delete;
    ScopedCurrentPath& operator=(const ScopedCurrentPath&) = delete;

private:
    fs::path previous_;
};

/// Writes one User Settings document beneath `root`.
void write_settings(const fs::path& root, const std::string& yaml) {
    std::ofstream settings(root / "CLASSIC Settings.yaml", std::ios::binary);
    settings << yaml;
}

/// Reads exact file bytes so read-only launch and rejected-save tests verify non-mutation.
std::string read_bytes(const fs::path& path) {
    std::ifstream input(path, std::ios::binary);
    REQUIRE(input.is_open());
    return {std::istreambuf_iterator<char>(input), std::istreambuf_iterator<char>()};
}

/// Creates an empty regular file beneath `root` (and its parent directories).
void touch_file(const fs::path& path) {
    fs::create_directories(path.parent_path());
    std::ofstream output(path, std::ios::binary);
    REQUIRE(output.is_open());
}

/// Collects Rust-ordered launch diagnostic codes into ordinary strings.
std::vector<std::string> diagnostic_codes(const scanner::ScanRunLaunchRequestDto& view) {
    std::vector<std::string> codes;
    codes.reserve(view.diagnostics.size());
    for (const auto& diagnostic : view.diagnostics) {
        codes.emplace_back(diagnostic.code);
    }
    return codes;
}

/// Collects Rust-ordered FormID database paths with slash normalization.
std::vector<std::string> formid_paths(const scanner::ScanRunLaunchRequestDto& view) {
    std::vector<std::string> paths;
    paths.reserve(view.configuration.formid_database_paths.size());
    for (const auto& path : view.configuration.formid_database_paths) {
        std::string text(path);
        for (char& ch : text) {
            if (ch == '\\') {
                ch = '/';
            }
        }
        paths.push_back(std::move(text));
    }
    return paths;
}

/// A current Fallout 4 document that saves a concrete value for every flag-backed option.
const std::string SAVED_FALLOUT4_SETTINGS = "schema_version: \"1.0\"\n"
                                            "CLASSIC_Settings:\n"
                                            "  Managed Game: Fallout 4\n"
                                            "  Game Version: NextGen\n"
                                            "  Max Concurrent Scans: 5\n"
                                            "  SCAN Custom Path: 'D:/CLASSIC/Saved Crash Logs'\n";

/// Launches through the CLI seam and returns the launched request's read-only view.
scanner::ScanRunLaunchRequestDto launch_view(const CliArgs& args, const fs::path& root) {
    auto launch = launch_cli_scan_run(args, root.string());
    REQUIRE(launch.has_value());
    REQUIRE_FALSE(scanner::scan_run_launch_error(**launch).has_error);
    return scanner::scan_run_launch_view(**launch);
}

} // namespace

TEST_CASE("CLI value flags win over saved User Settings for this run", "[cli][scan-launch]") {
    TemporaryDirectory root("classic-cli-launch-values");
    write_settings(root.path(), SAVED_FALLOUT4_SETTINGS);
    CliArgs args{};
    args.game_version = "Original";
    args.game_version_was_explicit = true;
    args.scan_path = "E:/One Shot Logs";
    args.max_concurrent = 7;
    args.max_concurrent_was_explicit = true;

    const auto view = launch_view(args, root.path());

    REQUIRE(std::string(view.configuration.game_version) == "Original");
    REQUIRE(view.configuration.has_max_concurrent);
    REQUIRE(view.configuration.max_concurrent == 7u);
    REQUIRE(view.standard_source.has_custom_scan_directory);
    REQUIRE(std::string(view.standard_source.custom_scan_directory) == "E:/One Shot Logs");
}

TEST_CASE("CLI value flags left out keep the saved values", "[cli][scan-launch]") {
    TemporaryDirectory root("classic-cli-launch-saved");
    write_settings(root.path(), SAVED_FALLOUT4_SETTINGS);

    // CLI11 fills `game_version` and `max_concurrent` with their defaults even when the flag is
    // absent; only the `*_was_explicit` facts may turn them into overrides.
    const auto view = launch_view(CliArgs{}, root.path());

    REQUIRE(std::string(view.configuration.game_version) == "NextGen");
    REQUIRE(view.configuration.has_max_concurrent);
    REQUIRE(view.configuration.max_concurrent == 5u);
    REQUIRE(std::string(view.standard_source.custom_scan_directory) == "D:/CLASSIC/Saved Crash Logs");
}

TEST_CASE("CLI --max-concurrent 0 overrides a saved limit with adaptive concurrency", "[cli][scan-launch]") {
    TemporaryDirectory root("classic-cli-launch-adaptive");
    write_settings(root.path(), SAVED_FALLOUT4_SETTINGS);
    CliArgs args{};
    args.max_concurrent = 0;
    args.max_concurrent_was_explicit = true;

    const auto view = launch_view(args, root.path());

    REQUIRE_FALSE(view.configuration.has_max_concurrent);
}

TEST_CASE("CLI on-only flags turn their option on for this run", "[cli][scan-launch]") {
    TemporaryDirectory root("classic-cli-launch-on-only");
    write_settings(root.path(), "schema_version: \"1.0\"\n"
                                "CLASSIC_Settings:\n"
                                "  Managed Game: Fallout 4\n"
                                "  FCX Mode: false\n"
                                "  Simplify Logs: false\n"
                                "  Show FormID Values: false\n");

    const auto saved = launch_view(CliArgs{}, root.path());
    REQUIRE_FALSE(saved.configuration.show_formid_values);
    REQUIRE_FALSE(saved.configuration.simplify_logs);
    REQUIRE_FALSE(saved.fcx_enabled);

    CliArgs args{};
    args.show_fid_values = true;
    args.simplify_logs = true;
    args.fcx_mode = true;
    const auto overridden = launch_view(args, root.path());
    REQUIRE(overridden.configuration.show_formid_values);
    REQUIRE(overridden.configuration.simplify_logs);
    REQUIRE(overridden.fcx_enabled);
}

TEST_CASE("CLI on-only flags left out never turn a saved option off", "[cli][scan-launch]") {
    TemporaryDirectory root("classic-cli-launch-on-saved");
    write_settings(root.path(), "schema_version: \"1.0\"\n"
                                "CLASSIC_Settings:\n"
                                "  Managed Game: Fallout 4\n"
                                "  Simplify Logs: true\n"
                                "  Show FormID Values: true\n");

    const auto view = launch_view(CliArgs{}, root.path());

    REQUIRE(view.configuration.show_formid_values);
    REQUIRE(view.configuration.simplify_logs);
}

TEST_CASE("CLI --game names the scanned game only when it is given", "[cli][scan-launch]") {
    TemporaryDirectory root("classic-cli-launch-game");
    write_settings(root.path(), "schema_version: \"1.0\"\n"
                                "CLASSIC_Settings:\n"
                                "  Managed Game: Fallout 4 VR\n");

    // CLI11 defaults `game` to Fallout4, so an absent flag must leave the managed game in charge.
    const auto managed = launch_view(CliArgs{}, root.path());
    REQUIRE(managed.configuration.game == scanner::ScanRunGameId::Fallout4VR);

    CliArgs args{};
    args.game = "Fallout4";
    args.game_was_explicit = true;
    const auto explicit_game = launch_view(args, root.path());
    REQUIRE(explicit_game.configuration.game == scanner::ScanRunGameId::Fallout4);
}

TEST_CASE("A CLI Standard scan from an unrelated folder looks for Crash Logs under the Installation Root",
          "[cli][scan-launch]") {
    TemporaryDirectory root("classic-cli-launch-root");
    TemporaryDirectory unrelated("classic-cli-launch-elsewhere");
    ScopedCurrentPath cwd(unrelated.path());

    const auto view = launch_view(CliArgs{}, root.path());

    REQUIRE(view.intent == scanner::ScanRunLaunchIntent::Standard);
    REQUIRE(fs::path(std::string(view.standard_source.base_directory)) == root.path());
    REQUIRE(fs::path(std::string(view.configuration.installation_root)) == root.path());
}

TEST_CASE("CLI positional paths launch a Targeted scan of exactly those inputs", "[cli][scan-launch]") {
    TemporaryDirectory root("classic-cli-launch-targeted");
    CliArgs args{};
    args.input_paths = {"C:/one crash.log", "C:/two"};

    const auto view = launch_view(args, root.path());

    REQUIRE(view.intent == scanner::ScanRunLaunchIntent::Targeted);
    REQUIRE(view.targeted_source.inputs.size() == 2);
    REQUIRE(std::string(view.targeted_source.inputs[0]) == "C:/one crash.log");
    REQUIRE(std::string(view.targeted_source.inputs[1]) == "C:/two");
}

TEST_CASE("CLI saves --unsolved-logs-destination before the launch reads User Settings", "[cli][scan-launch]") {
    TemporaryDirectory root("classic-cli-launch-destination");
    CliArgs args{};
    args.unsolved_logs_destination = "D:/CLASSIC/Unsolved";

    const auto view = launch_view(args, root.path());

    // The launch read the destination the explicit User Settings Update had just committed.
    REQUIRE(view.configuration.has_configured_unsolved_logs_destination);
    REQUIRE(std::string(view.configuration.configured_unsolved_logs_destination) == "D:/CLASSIC/Unsolved");
    const auto saved = classic::settings::user_settings_open_gui_settings(root.path().string()).crash_log_scan;
    REQUIRE(std::string(saved.unsolved_logs_destination) == "D:/CLASSIC/Unsolved");

    CliArgs reset{};
    reset.reset_unsolved_logs_destination = true;
    const auto after_reset = launch_view(reset, root.path());
    REQUIRE_FALSE(after_reset.configuration.has_configured_unsolved_logs_destination);
}

TEST_CASE("CLI does not launch when the Unsolved Logs Destination cannot be saved", "[cli][scan-launch]") {
    TemporaryDirectory root("classic-cli-launch-rejected");
    write_settings(root.path(), "CLASSIC_Settings: [\n");
    CliArgs args{};
    args.unsolved_logs_destination = "D:/CLASSIC/Unsolved";

    REQUIRE_FALSE(launch_cli_scan_run(args, root.path().string()).has_value());
}

TEST_CASE("CLI shows launch diagnostics from their Display Content lines", "[cli][scan-launch][render]") {
    TemporaryDirectory root("classic-cli-launch-diagnostics");
    write_settings(root.path(), "CLASSIC_Settings: [\n");

    const auto view = launch_view(CliArgs{}, root.path());
    const auto messages = describe_cli_scan_run_launch(view);

    // A malformed document still launches; what the CLI shows about it is Rust's lines, in order,
    // one message each, routed by the severity Rust gave them.
    REQUIRE_FALSE(view.display_lines.empty());
    REQUIRE(messages.size() == view.display_lines.size());
    for (std::size_t index = 0; index < messages.size(); ++index) {
        REQUIRE_FALSE(view.display_lines[index].plain_text.empty());
        REQUIRE(messages[index].text == std::string(view.display_lines[index].plain_text));
        const bool attention = view.display_lines[index].severity == scanner::ScanRunDisplaySeverity::Warning ||
                               view.display_lines[index].severity == scanner::ScanRunDisplaySeverity::Failure;
        REQUIRE(messages[index].error == attention);
    }
}

TEST_CASE("CLI names the launched game with Rust's game token", "[cli][scan-launch]") {
    REQUIRE(cli_scan_run_game_token(scanner::ScanRunGameId::Fallout4) == "Fallout4");
    REQUIRE(cli_scan_run_game_token(scanner::ScanRunGameId::Fallout4VR) == "Fallout4VR");
}

TEST_CASE("CLI scan launch projects FormID databases without mutating User Settings",
          "[cli][scan-launch][settings]") {
    TemporaryDirectory root("classic-cli-launch-formid-projection");

    SECTION("Fallout 4 canonical current nested settings") {
        write_settings(root.path(),
                       "schema_version: \"1.0\"\n"
                       "CLASSIC_Settings:\n"
                       "  Managed Game: Fallout 4\n"
                       "  Game Version: auto\n"
                       "  Max Concurrent Scans: 0\n"
                       "  FormID Databases:\n"
                       "    Fallout4:\n"
                       "      - databases/Fallout4 FormIDs.db\n");
        const auto settings_path = root.path() / "CLASSIC Settings.yaml";
        const auto before = read_bytes(settings_path);

        CliArgs args{};
        args.game_version = "Original";
        args.game_version_was_explicit = true;
        args.max_concurrent = 3;
        args.max_concurrent_was_explicit = true;
        const auto view = launch_view(args, root.path());

        REQUIRE(view.configuration.game == scanner::ScanRunGameId::Fallout4);
        REQUIRE(std::string(view.configuration.game_version) == "Original");
        REQUIRE(view.configuration.has_max_concurrent);
        REQUIRE(view.configuration.max_concurrent == 3u);
        REQUIRE(formid_paths(view) == std::vector<std::string>{"databases/Fallout4 FormIDs.db"});
        REQUIRE(view.diagnostics.empty());
        REQUIRE(read_bytes(settings_path) == before);
    }

    SECTION("Fallout 4 VR reads shared then legacy FormID database rows") {
        write_settings(root.path(),
                       "schema_version: \"1.0\"\n"
                       "CLASSIC_Settings:\n"
                       "  Managed Game: Fallout 4 VR\n"
                       "  Game Version: VR\n"
                       "  FormID Databases:\n"
                       "    Fallout4:\n"
                       "      - databases/Fallout4 FormIDs.db\n"
                       "      - databases/Shared Extra FormIDs.db\n"
                       "    Fallout4VR:\n"
                       "      - databases/Fallout4 FormIDs.db\n"
                       "      - databases/Legacy VR FormIDs.db\n"
                       "    Skyrim:\n"
                       "      - databases/Skyrim FormIDs.db\n");
        const auto settings_path = root.path() / "CLASSIC Settings.yaml";
        const auto before = read_bytes(settings_path);

        const auto view = launch_view(CliArgs{}, root.path());

        REQUIRE(view.configuration.game == scanner::ScanRunGameId::Fallout4VR);
        REQUIRE(std::string(view.configuration.game_version) == "VR");
        REQUIRE(formid_paths(view) ==
                std::vector<std::string>{"databases/Fallout4 FormIDs.db", "databases/Shared Extra FormIDs.db",
                                         "databases/Legacy VR FormIDs.db"});
        REQUIRE(view.diagnostics.empty());
        REQUIRE(read_bytes(settings_path) == before);
    }
}

TEST_CASE("CLI explicit destination save preserves unknown sections and emits zero bootstrap diagnostics",
          "[cli][scan-launch][settings]") {
    TemporaryDirectory root("classic-cli-launch-save-unknowns");
    const auto settings_path = root.path() / "CLASSIC Settings.yaml";

    CliArgs bootstrap_args{};
    bootstrap_args.unsolved_logs_destination = "D:/Receipt/Unsolved";
    const auto bootstrap = launch_view(bootstrap_args, root.path());
    REQUIRE(bootstrap.diagnostics.empty());
    REQUIRE(bootstrap.configuration.has_configured_unsolved_logs_destination);
    REQUIRE(std::string(bootstrap.configuration.configured_unsolved_logs_destination) == "D:/Receipt/Unsolved");

    write_settings(root.path(),
                   "schema_version: \"1.0\"\n"
                   "CLASSIC_Settings:\n"
                   "  Update Check: true\n"
                   "ThirdPartyPlugin:\n"
                   "  enabled: true\n");

    const auto after_save = launch_view(bootstrap_args, root.path());
    REQUIRE(after_save.configuration.has_configured_unsolved_logs_destination);
    REQUIRE(std::string(after_save.configuration.configured_unsolved_logs_destination) == "D:/Receipt/Unsolved");

    CliArgs reset{};
    reset.reset_unsolved_logs_destination = true;
    const auto reopened = launch_view(reset, root.path());
    REQUIRE_FALSE(reopened.configuration.has_configured_unsolved_logs_destination);
    REQUIRE(read_bytes(settings_path).find("ThirdPartyPlugin") != std::string::npos);
}

TEST_CASE("CLI launch on degraded User Settings carries typed diagnostics and refuses saves without writing",
          "[cli][scan-launch][settings]") {
    TemporaryDirectory root("classic-cli-launch-degraded");
    write_settings(root.path(),
                   "schema_version: \"1.0\"\n"
                   "CLASSIC_Settings:\n"
                   "  Update Check: true\n"
                   "  Broken Sequence: [one, two\n");
    const auto settings_path = root.path() / "CLASSIC Settings.yaml";
    const auto before = read_bytes(settings_path);

    const auto launched = launch_view(CliArgs{}, root.path());
    REQUIRE(diagnostic_codes(launched) ==
            std::vector<std::string>{"malformed_document", "commit_blocked_untrusted_document"});
    REQUIRE(launched.display_lines.size() == launched.diagnostics.size());
    REQUIRE(read_bytes(settings_path) == before);

    CliArgs save_args{};
    save_args.unsolved_logs_destination = "D:/Receipt/Unsolved";
    REQUIRE_FALSE(launch_cli_scan_run(save_args, root.path().string()).has_value());
    REQUIRE(read_bytes(settings_path) == before);
}

TEST_CASE("CLI launch normalizes AE version alias and treats explicit managed game as unchanged",
          "[cli][scan-launch]") {
    TemporaryDirectory root("classic-cli-launch-ae-managed");
    write_settings(root.path(), SAVED_FALLOUT4_SETTINGS);
    const auto settings_path = root.path() / "CLASSIC Settings.yaml";
    const auto before = read_bytes(settings_path);

    SECTION("AE version alias parsed from CLI args normalizes to AnniversaryEdition in Rust") {
        char arg0[] = "classic-cli";
        char arg1[] = "--game-version";
        char arg2[] = "AE";
        char* argv[] = {arg0, arg1, arg2};
        const CliArgs args = parse_args(3, argv);
        REQUIRE(args.game_version == "AE");
        REQUIRE(args.game_version_was_explicit);

        const auto view = launch_view(args, root.path());

        REQUIRE(std::string(view.configuration.game_version) == "AnniversaryEdition");
        REQUIRE(view.diagnostics.empty());
        REQUIRE(read_bytes(settings_path) == before);
    }

    SECTION("naming the managed game explicitly is not a game difference") {
        CliArgs args{};
        args.game = "Fallout4";
        args.game_was_explicit = true;

        const auto view = launch_view(args, root.path());

        REQUIRE(view.configuration.game == scanner::ScanRunGameId::Fallout4);
        REQUIRE(std::string(view.configuration.game_version) == "NextGen");
        REQUIRE(view.configuration.has_max_concurrent);
        REQUIRE(view.configuration.max_concurrent == 5u);
        REQUIRE(view.diagnostics.empty());
        REQUIRE(read_bytes(settings_path) == before);
    }
}

TEST_CASE("CXX scan_run_launch covers no_scan_path, schema fallbacks, empty targeted error, and game-difference withholding",
          "[bridge][scan-launch]") {
    SECTION("no_scan_path override withholds saved custom scan folder") {
        TemporaryDirectory root("classic-bridge-launch-no-scan-path");
        write_settings(root.path(),
                       "schema_version: \"1.0\"\n"
                       "CLASSIC_Settings:\n"
                       "  Managed Game: Fallout 4\n"
                       "  Move Unsolved Logs: false\n"
                       "  SCAN Custom Path: '" +
                           (root.path() / "Saved Custom Logs").generic_string() + "'\n");

        scanner::ScanRunLaunchOverridesDto overrides{};
        overrides.no_scan_path = true;
        auto launch = scanner::scan_run_launch_standard(root.path().string(), overrides);
        REQUIRE_FALSE(scanner::scan_run_launch_error(*launch).has_error);
        const auto view = scanner::scan_run_launch_view(*launch);
        REQUIRE_FALSE(view.standard_source.has_custom_scan_directory);
        REQUIRE(view.diagnostics.empty());
    }

    SECTION("newer major schema falls back to defaults with typed diagnostics") {
        TemporaryDirectory root("classic-bridge-launch-newer-major");
        write_settings(root.path(),
                       "schema_version: \"99.0\"\n"
                       "CLASSIC_Settings:\n"
                       "  Managed Game: Fallout 4 VR\n"
                       "  FCX Mode: true\n"
                       "  Max Concurrent Scans: 9\n");
        const auto before = read_bytes(root.path() / "CLASSIC Settings.yaml");

        auto launch = scanner::scan_run_launch_standard(root.path().string(), scanner::ScanRunLaunchOverridesDto{});
        REQUIRE_FALSE(scanner::scan_run_launch_error(*launch).has_error);
        const auto view = scanner::scan_run_launch_view(*launch);
        REQUIRE(view.configuration.game == scanner::ScanRunGameId::Fallout4);
        REQUIRE(std::string(view.configuration.game_version) == "auto");
        REQUIRE_FALSE(view.fcx_enabled);
        REQUIRE_FALSE(view.configuration.has_max_concurrent);
        REQUIRE(diagnostic_codes(view) ==
                std::vector<std::string>{"unsupported_future_major_schema", "commit_blocked_untrusted_document"});
        REQUIRE(view.display_lines.size() == view.diagnostics.size());
        REQUIRE(read_bytes(root.path() / "CLASSIC Settings.yaml") == before);
    }

    SECTION("settings needing migration still launch with saved values and migration diagnostic") {
        TemporaryDirectory root("classic-bridge-launch-needs-migration");
        write_settings(root.path(),
                       "CLASSIC_Settings:\n"
                       "  Managed Game: Fallout 4\n"
                       "  Game Version: Original\n"
                       "  Max Concurrent Scans: 2\n");
        const auto before = read_bytes(root.path() / "CLASSIC Settings.yaml");

        auto launch = scanner::scan_run_launch_standard(root.path().string(), scanner::ScanRunLaunchOverridesDto{});
        REQUIRE_FALSE(scanner::scan_run_launch_error(*launch).has_error);
        const auto view = scanner::scan_run_launch_view(*launch);
        REQUIRE(std::string(view.configuration.game_version) == "Original");
        REQUIRE(view.configuration.has_max_concurrent);
        REQUIRE(view.configuration.max_concurrent == 2u);
        REQUIRE(view.unsolved_logs == scanner::ScanRunLaunchUnsolvedLogs::MoveToConfiguredOrDefault);
        REQUIRE(diagnostic_codes(view) == std::vector<std::string>{"migration_required_unversioned_document"});
        REQUIRE(view.display_lines.size() == view.diagnostics.size());
        REQUIRE(read_bytes(root.path() / "CLASSIC Settings.yaml") == before);
    }

    SECTION("targeted launch with empty inputs returns TargetedWithoutInputs typed error") {
        TemporaryDirectory root("classic-bridge-launch-empty-targeted");
        write_settings(root.path(), SAVED_FALLOUT4_SETTINGS);

        rust::Vec<rust::String> empty_inputs;
        auto launch =
            scanner::scan_run_launch_targeted(root.path().string(), empty_inputs, scanner::ScanRunLaunchOverridesDto{});
        const auto error = scanner::scan_run_launch_error(*launch);
        REQUIRE(error.has_error);
        REQUIRE(error.kind == scanner::ScanRunLaunchErrorKind::TargetedWithoutInputs);
    }

    SECTION("non-managed game override withholds saved game-specific values and emits typed diagnostics") {
        TemporaryDirectory root("classic-bridge-launch-non-managed");
        write_settings(root.path(),
                       "schema_version: \"1.0\"\n"
                       "CLASSIC_Settings:\n"
                       "  Managed Game: Fallout 4\n"
                       "  Game Version: NextGen\n"
                       "  FCX Mode: true\n"
                       "  Move Unsolved Logs: false\n"
                       "  SCAN Custom Path: 'C:/Saved Custom Logs'\n"
                       "  Game Folder Path: 'C:/Games/Fallout 4'\n"
                       "  Documents Folder Path: 'C:/Users/Player/Documents/My Games/Fallout4'\n"
                       "  Game EXE Path: 'C:/Games/Fallout 4/Fallout4.exe'\n");

        scanner::ScanRunLaunchOverridesDto base_override{};
        base_override.has_game = true;
        base_override.game = scanner::ScanRunGameId::Fallout4VR;

        // Standard: all four saved game-specific values are withheld.
        auto standard_launch = scanner::scan_run_launch_standard(root.path().string(), base_override);
        REQUIRE_FALSE(scanner::scan_run_launch_error(*standard_launch).has_error);
        const auto standard_view = scanner::scan_run_launch_view(*standard_launch);
        REQUIRE(standard_view.configuration.game == scanner::ScanRunGameId::Fallout4VR);
        REQUIRE(std::string(standard_view.configuration.game_version) == "auto");
        REQUIRE_FALSE(standard_view.fcx_enabled);
        REQUIRE_FALSE(standard_view.standard_source.has_custom_scan_directory);
        REQUIRE(standard_view.diagnostics.size() == 4);
        REQUIRE(standard_view.diagnostics[0].kind == scanner::ScanRunLaunchDiagnosticKind::GameVersionNotApplied);
        REQUIRE(standard_view.diagnostics[1].kind == scanner::ScanRunLaunchDiagnosticKind::FcxModeNotApplied);
        REQUIRE(standard_view.diagnostics[2].kind == scanner::ScanRunLaunchDiagnosticKind::CustomScanFolderNotApplied);
        REQUIRE(standard_view.diagnostics[3].kind == scanner::ScanRunLaunchDiagnosticKind::SetupFoldersNotApplied);
        REQUIRE(standard_view.display_lines.size() == standard_view.diagnostics.size());

        // Explicit overrides suppress their matching diagnostics while remaining values stay withheld.
        auto explicit_override = base_override;
        explicit_override.has_game_version = true;
        explicit_override.game_version = "VR";
        explicit_override.has_scan_path = true;
        explicit_override.scan_path = (root.path() / "One-off Logs").string();
        auto explicit_launch = scanner::scan_run_launch_standard(root.path().string(), explicit_override);
        const auto explicit_view = scanner::scan_run_launch_view(*explicit_launch);
        REQUIRE(std::string(explicit_view.configuration.game_version) == "VR");
        REQUIRE(explicit_view.standard_source.has_custom_scan_directory);
        REQUIRE(diagnostic_codes(explicit_view) ==
                std::vector<std::string>{"fcx_mode_not_applied", "setup_folders_not_applied"});

        // Targeted: withholds game_version, fcx_mode, and setup_folders (no custom_scan_folder).
        rust::Vec<rust::String> inputs;
        inputs.push_back((root.path() / "crash.log").string());
        auto targeted_launch = scanner::scan_run_launch_targeted(root.path().string(), inputs, base_override);
        const auto targeted_view = scanner::scan_run_launch_view(*targeted_launch);
        REQUIRE(targeted_view.intent == scanner::ScanRunLaunchIntent::Targeted);
        REQUIRE_FALSE(targeted_view.fcx_enabled);
        REQUIRE(diagnostic_codes(targeted_view) ==
                std::vector<std::string>{"game_version_not_applied", "fcx_mode_not_applied",
                                         "setup_folders_not_applied"});
    }
}

TEST_CASE("CXX scan_run_launch resolves FCX setup context and surfaces XseLogInspect failures",
          "[bridge][scan-launch][fcx]") {
    SECTION("Fallout 4 saved setup context resolves game, docs, exe, and f4se.log") {
        TemporaryDirectory root("classic-bridge-launch-fcx-fo4");
        const std::string root_str = root.path().generic_string();
        write_settings(root.path(),
                       "schema_version: \"1.0\"\n"
                       "CLASSIC_Settings:\n"
                       "  Managed Game: Fallout 4\n"
                       "  Game Version: NextGen\n"
                       "  FCX Mode: true\n"
                       "  Move Unsolved Logs: false\n"
                       "  Max Concurrent Scans: 2\n"
                       "  Game Folder Path: '" +
                           root_str +
                           "/Fallout 4'\n"
                           "  Game EXE Path: '" +
                           root_str +
                           "/Fallout 4/Fallout4.exe'\n"
                           "  Documents Folder Path: '" +
                           root_str + "/Documents'\n");
        touch_file(root.path() / "Fallout 4" / "Fallout4.exe");
        touch_file(root.path() / "Documents" / "F4SE" / "f4se.log");

        auto launch = scanner::scan_run_launch_standard(root.path().string(), scanner::ScanRunLaunchOverridesDto{});
        REQUIRE_FALSE(scanner::scan_run_launch_error(*launch).has_error);
        const auto view = scanner::scan_run_launch_view(*launch);
        REQUIRE(view.fcx_enabled);
        REQUIRE(view.standard_source.has_configured_documents_root);
        REQUIRE(fs::path(std::string(view.standard_source.configured_documents_root)) == root.path() / "Documents");
        REQUIRE(view.setup_context.has_game_root);
        REQUIRE(fs::path(std::string(view.setup_context.game_root)) == root.path() / "Fallout 4");
        REQUIRE(view.setup_context.has_docs_root);
        REQUIRE(fs::path(std::string(view.setup_context.docs_root)) == root.path() / "Documents");
        REQUIRE(view.setup_context.has_game_exe_path);
        REQUIRE(fs::path(std::string(view.setup_context.game_exe_path)) == root.path() / "Fallout 4" / "Fallout4.exe");
        REQUIRE(view.setup_context.has_xse_log_path);
        REQUIRE(fs::path(std::string(view.setup_context.xse_log_path)) ==
                root.path() / "Documents" / "F4SE" / "f4se.log");
    }

    SECTION("Fallout 4 VR picks f4sevr.log over f4se.log") {
        TemporaryDirectory root("classic-bridge-launch-fcx-vr");
        const std::string root_str = root.path().generic_string();
        write_settings(root.path(),
                       "schema_version: \"1.0\"\n"
                       "CLASSIC_Settings:\n"
                       "  Managed Game: Fallout 4 VR\n"
                       "  Game Version: VR\n"
                       "  FCX Mode: true\n"
                       "  Move Unsolved Logs: false\n"
                       "  Game Folder Path: '" +
                           root_str +
                           "/Fallout 4 VR'\n"
                           "  Documents Folder Path: '" +
                           root_str + "/Documents'\n");
        touch_file(root.path() / "Documents" / "F4SE" / "f4se.log");
        touch_file(root.path() / "Documents" / "F4SE" / "f4sevr.log");

        auto launch = scanner::scan_run_launch_standard(root.path().string(), scanner::ScanRunLaunchOverridesDto{});
        REQUIRE_FALSE(scanner::scan_run_launch_error(*launch).has_error);
        const auto view = scanner::scan_run_launch_view(*launch);
        REQUIRE(view.fcx_enabled);
        REQUIRE(view.configuration.game == scanner::ScanRunGameId::Fallout4VR);
        REQUIRE(view.setup_context.has_xse_log_path);
        REQUIRE(fs::path(std::string(view.setup_context.xse_log_path)) ==
                root.path() / "Documents" / "F4SE" / "f4sevr.log");
    }

    SECTION("FCX launches when setup folders and XSE log are missing on disk") {
        TemporaryDirectory root("classic-bridge-launch-fcx-missing");
        const std::string root_str = root.path().generic_string();
        write_settings(root.path(),
                       "schema_version: \"1.0\"\n"
                       "CLASSIC_Settings:\n"
                       "  Managed Game: Fallout 4\n"
                       "  Game Version: NextGen\n"
                       "  FCX Mode: true\n"
                       "  Game Folder Path: '" +
                           root_str +
                           "/Fallout 4'\n"
                           "  Documents Folder Path: '" +
                           root_str + "/Documents'\n");

        auto launch = scanner::scan_run_launch_standard(root.path().string(), scanner::ScanRunLaunchOverridesDto{});
        REQUIRE_FALSE(scanner::scan_run_launch_error(*launch).has_error);
        const auto view = scanner::scan_run_launch_view(*launch);
        REQUIRE(view.fcx_enabled);
        REQUIRE(view.setup_context.has_game_root);
        REQUIRE(view.setup_context.has_docs_root);
        REQUIRE_FALSE(view.setup_context.has_xse_log_path);
    }

    SECTION("fcx_mode override gives a targeted scan its setup context") {
        TemporaryDirectory root("classic-bridge-launch-fcx-targeted");
        const std::string root_str = root.path().generic_string();
        write_settings(root.path(),
                       "schema_version: \"1.0\"\n"
                       "CLASSIC_Settings:\n"
                       "  Managed Game: Fallout 4\n"
                       "  Game Version: NextGen\n"
                       "  FCX Mode: false\n"
                       "  Game Folder Path: '" +
                           root_str +
                           "/Fallout 4'\n"
                           "  Documents Folder Path: '" +
                           root_str + "/Documents'\n");
        touch_file(root.path() / "Documents" / "F4SE" / "f4se.log");

        rust::Vec<rust::String> inputs;
        inputs.push_back((root.path() / "crash-one.log").string());
        scanner::ScanRunLaunchOverridesDto overrides{};
        overrides.fcx_mode = true;
        auto launch = scanner::scan_run_launch_targeted(root.path().string(), inputs, overrides);
        REQUIRE_FALSE(scanner::scan_run_launch_error(*launch).has_error);
        const auto view = scanner::scan_run_launch_view(*launch);
        REQUIRE(view.intent == scanner::ScanRunLaunchIntent::Targeted);
        REQUIRE(view.fcx_enabled);
        REQUIRE(view.setup_context.has_xse_log_path);
        REQUIRE(fs::path(std::string(view.setup_context.xse_log_path)) ==
                root.path() / "Documents" / "F4SE" / "f4se.log");
    }

    SECTION("uninspectable documents folder produces XseLogInspect typed error") {
        TemporaryDirectory root("classic-bridge-launch-fcx-uninspectable");
        write_settings(root.path(),
                       "schema_version: \"1.0\"\n"
                       "CLASSIC_Settings:\n"
                       "  Managed Game: Fallout 4\n"
                       "  Game Version: NextGen\n"
                       "  FCX Mode: true\n"
                       "  Documents Folder Path: \"/bad\\0docs\"\n");

        auto launch = scanner::scan_run_launch_standard(root.path().string(), scanner::ScanRunLaunchOverridesDto{});
        const auto error = scanner::scan_run_launch_error(*launch);
        REQUIRE(error.has_error);
        REQUIRE(error.kind == scanner::ScanRunLaunchErrorKind::XseLogInspect);
    }
}
