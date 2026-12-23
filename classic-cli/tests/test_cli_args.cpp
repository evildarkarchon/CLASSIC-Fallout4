#include <catch2/catch_test_macros.hpp>

#include "cli_args.h"
#include "classic_cxx_bridge/settings.h"

#include <string>
#include <vector>

/// Helper: convert a vector of strings into argc/argv suitable for parse_args.
/// The first element should be the program name (convention).
struct ArgvBuilder {
    std::vector<std::string> args;
    std::vector<char*> ptrs;

    explicit ArgvBuilder(std::initializer_list<std::string> list)
        : args(list) {
        ptrs.reserve(args.size());
        for (auto& s : args) {
            ptrs.push_back(s.data());
        }
    }

    int argc() const { return static_cast<int>(ptrs.size()); }
    char** argv() { return ptrs.data(); }
};

TEST_CASE("CliArgs defaults", "[cli_args]") {
    ArgvBuilder ab({"classic-cli"});
    CliArgs args = parse_args(ab.argc(), ab.argv());

    REQUIRE(args.game == "Fallout4");
    REQUIRE(args.game_version == "auto");
    REQUIRE_FALSE(args.game_was_explicit);
    REQUIRE_FALSE(args.game_version_was_explicit);
    REQUIRE(args.fcx_mode == false);
    REQUIRE(args.show_fid_values == false);
    REQUIRE(args.simplify_logs == false);
    REQUIRE(args.scan_path.empty());
    REQUIRE(args.unsolved_logs_destination.empty());
    REQUIRE(args.reset_unsolved_logs_destination == false);
    REQUIRE(args.max_concurrent == 0);
    REQUIRE_FALSE(args.max_concurrent_was_explicit);
    REQUIRE(args.version_flag == false);
    REQUIRE(args.check_yaml_updates == false);
    REQUIRE(args.apply_yaml_updates == false);
    REQUIRE(args.rollback_yaml_updates == false);
}

TEST_CASE("CliArgs game selection", "[cli_args]") {
    SECTION("Fallout4 (explicit)") {
        ArgvBuilder ab({"classic-cli", "--game", "Fallout4"});
        CliArgs args = parse_args(ab.argc(), ab.argv());
        REQUIRE(args.game == "Fallout4");
        REQUIRE(args.game_was_explicit);
    }

    SECTION("default is Fallout4 and not explicit") {
        ArgvBuilder ab({"classic-cli"});
        CliArgs args = parse_args(ab.argc(), ab.argv());
        REQUIRE(args.game == "Fallout4");
        REQUIRE_FALSE(args.game_was_explicit);
    }

    // NOTE: Invalid --game values cause CLI11 to call std::exit(),
    // so we can't test rejection here. That's covered by the
    // PowerShell integration test (Test 7).
    //
    // `Skyrim` is one of those rejected values now. It used to be accepted
    // here, but `CLASSIC Data/databases/` ships no `CLASSIC Skyrim.yaml` and
    // config core answers `UnsupportedGame` for Skyrim, so accepting it only
    // deferred a guaranteed failure to Installed YAML Data intake.
}

TEST_CASE("CliArgs boolean flags", "[cli_args]") {
    SECTION("--game-version sets version mode") {
        ArgvBuilder ab({"classic-cli", "--game-version", "VR"});
        CliArgs args = parse_args(ab.argc(), ab.argv());
        REQUIRE(args.game_version == "VR");
        REQUIRE(args.game_version_was_explicit);
    }

    SECTION("--fcx-mode enables FCX") {
        ArgvBuilder ab({"classic-cli", "--fcx-mode"});
        CliArgs args = parse_args(ab.argc(), ab.argv());
        REQUIRE(args.fcx_mode == true);
    }

    SECTION("--show-fid-values enables FormID display") {
        ArgvBuilder ab({"classic-cli", "--show-fid-values"});
        CliArgs args = parse_args(ab.argc(), ab.argv());
        REQUIRE(args.show_fid_values == true);
    }

    SECTION("--simplify-logs enables log simplification") {
        ArgvBuilder ab({"classic-cli", "--simplify-logs"});
        CliArgs args = parse_args(ab.argc(), ab.argv());
        REQUIRE(args.simplify_logs == true);
    }

    SECTION("--version sets version flag") {
        ArgvBuilder ab({"classic-cli", "--version"});
        CliArgs args = parse_args(ab.argc(), ab.argv());
        REQUIRE(args.version_flag == true);
    }

    SECTION("--check-yaml-updates sets YAML check flag") {
        ArgvBuilder ab({"classic-cli", "--check-yaml-updates"});
        CliArgs args = parse_args(ab.argc(), ab.argv());
        REQUIRE(args.check_yaml_updates == true);
    }

    SECTION("--apply-yaml-updates sets YAML apply flag") {
        ArgvBuilder ab({"classic-cli", "--apply-yaml-updates"});
        CliArgs args = parse_args(ab.argc(), ab.argv());
        REQUIRE(args.apply_yaml_updates == true);
    }

    SECTION("--rollback-yaml-updates sets YAML rollback flag") {
        ArgvBuilder ab({"classic-cli", "--rollback-yaml-updates"});
        CliArgs args = parse_args(ab.argc(), ab.argv());
        REQUIRE(args.rollback_yaml_updates == true);
    }
}

TEST_CASE("CliArgs scan-path and max-concurrent", "[cli_args]") {
    SECTION("--scan-path sets custom directory") {
        ArgvBuilder ab({"classic-cli", "--scan-path", "C:/my/logs"});
        CliArgs args = parse_args(ab.argc(), ab.argv());
        REQUIRE(args.scan_path == "C:/my/logs");
    }

    SECTION("--max-concurrent sets thread limit") {
        ArgvBuilder ab({"classic-cli", "--max-concurrent", "8"});
        CliArgs args = parse_args(ab.argc(), ab.argv());
        REQUIRE(args.max_concurrent == 8);
        REQUIRE(args.max_concurrent_was_explicit);
    }

    SECTION("--max-concurrent 0 marks adaptive concurrency as an explicit override") {
        ArgvBuilder ab({"classic-cli", "--max-concurrent", "0"});
        CliArgs args = parse_args(ab.argc(), ab.argv());
        REQUIRE(args.max_concurrent == 0);
        REQUIRE(args.max_concurrent_was_explicit);
    }

    SECTION("--unsolved-logs-destination sets persistent destination") {
        ArgvBuilder ab({"classic-cli", "--unsolved-logs-destination", "C:/CLASSIC/Unsolved"});
        CliArgs args = parse_args(ab.argc(), ab.argv());
        REQUIRE(args.unsolved_logs_destination == "C:/CLASSIC/Unsolved");
        REQUIRE(args.reset_unsolved_logs_destination == false);
    }

    SECTION("--reset-unsolved-logs-destination requests canonical reset") {
        ArgvBuilder ab({"classic-cli", "--reset-unsolved-logs-destination"});
        CliArgs args = parse_args(ab.argc(), ab.argv());
        REQUIRE(args.reset_unsolved_logs_destination == true);
        REQUIRE(args.unsolved_logs_destination.empty());
    }
}

TEST_CASE("CliArgs combined flags", "[cli_args]") {
    ArgvBuilder ab({"classic-cli", "--game", "Fallout4", "--game-version", "VR", "--fcx-mode", "--scan-path",
                    "/tmp/crashes", "--max-concurrent", "4"});
    CliArgs args = parse_args(ab.argc(), ab.argv());

    REQUIRE(args.game == "Fallout4");
    REQUIRE(args.game_version == "VR");
    REQUIRE(args.fcx_mode == true);
    REQUIRE(args.scan_path == "/tmp/crashes");
    REQUIRE(args.max_concurrent == 4);
}

TEST_CASE("CliArgs positional input paths", "[cli_args]") {
    SECTION("single positional path") {
        ArgvBuilder ab({"classic-cli", "C:/my/crash-2024-01-01.log"});
        CliArgs args = parse_args(ab.argc(), ab.argv());
        REQUIRE(args.input_paths.size() == 1);
        REQUIRE(args.input_paths[0] == "C:/my/crash-2024-01-01.log");
        REQUIRE(args.scan_path.empty());
    }

    SECTION("multiple positional paths") {
        ArgvBuilder ab({"classic-cli", "C:/logs/crash-a.log", "D:/other/dir"});
        CliArgs args = parse_args(ab.argc(), ab.argv());
        REQUIRE(args.input_paths.size() == 2);
        REQUIRE(args.input_paths[0] == "C:/logs/crash-a.log");
        REQUIRE(args.input_paths[1] == "D:/other/dir");
    }

    SECTION("no positional paths leaves input_paths empty") {
        ArgvBuilder ab({"classic-cli"});
        CliArgs args = parse_args(ab.argc(), ab.argv());
        REQUIRE(args.input_paths.empty());
    }

    SECTION("positional paths with flags") {
        ArgvBuilder ab({"classic-cli", "--fcx-mode", "C:/logs/crash-a.log", "--max-concurrent", "4"});
        CliArgs args = parse_args(ab.argc(), ab.argv());
        REQUIRE(args.fcx_mode == true);
        REQUIRE(args.max_concurrent == 4);
        REQUIRE(args.input_paths.size() == 1);
        REQUIRE(args.input_paths[0] == "C:/logs/crash-a.log");
    }
}

TEST_CASE("CliArgs scan-path still works without positional inputs", "[cli_args]") {
    ArgvBuilder ab({"classic-cli", "--scan-path", "D:/custom"});
    CliArgs args = parse_args(ab.argc(), ab.argv());
    REQUIRE(args.scan_path == "D:/custom");
    REQUIRE(args.input_paths.empty());
}

// NOTE: parse_args exits the process on --help or invalid arguments;
// try_parse_args exercises the exact same CLI11 parser in-process so every
// core-sourced limit, option, and path check is verified directly.

TEST_CASE("CliArgs sources limits, game version tokens, and path absoluteness from classic::settings",
          "[cli_args][bridge]") {
    const auto metadata = classic::settings::user_settings_validation_metadata();

    SECTION("--help advertises core max-concurrent limit and every core game-version token plus AE") {
        ArgvBuilder ab({"classic-cli", "--help"});
        const CliParseResult result = try_parse_args(ab.argc(), ab.argv());

        REQUIRE_FALSE(result.ok);
        REQUIRE(result.exit_code == 0);
        REQUIRE(result.stdout_text.find(std::to_string(metadata.max_concurrent_scans_max)) != std::string::npos);
        for (const auto& option : metadata.game_version_options) {
            REQUIRE(result.stdout_text.find(std::string(option.token)) != std::string::npos);
        }
        REQUIRE(result.stdout_text.find("AE") != std::string::npos);
    }

    SECTION("--max-concurrent accepts core bounds and rejects above core max") {
        const std::string max_text = std::to_string(metadata.max_concurrent_scans_max);
        ArgvBuilder at_max({"classic-cli", "--max-concurrent", max_text});
        const CliParseResult accepted = try_parse_args(at_max.argc(), at_max.argv());
        REQUIRE(accepted.ok);
        REQUIRE(accepted.args.max_concurrent == metadata.max_concurrent_scans_max);
        REQUIRE(accepted.args.max_concurrent_was_explicit);

        const std::string over_max_text = std::to_string(metadata.max_concurrent_scans_max + 1u);
        ArgvBuilder over_max({"classic-cli", "--max-concurrent", over_max_text});
        const CliParseResult rejected = try_parse_args(over_max.argc(), over_max.argv());
        REQUIRE_FALSE(rejected.ok);
        REQUIRE(rejected.exit_code != 0);
    }

    SECTION("--game-version accepts every core token plus AE shorthand without C++ rewriting") {
        for (const auto& option : metadata.game_version_options) {
            const std::string token(option.token);
            ArgvBuilder ab({"classic-cli", "--game-version", token});
            const CliParseResult result = try_parse_args(ab.argc(), ab.argv());
            REQUIRE(result.ok);
            REQUIRE(result.args.game_version == token);
            REQUIRE(result.args.game_version_was_explicit);
        }

        ArgvBuilder ae({"classic-cli", "--game-version", "AE"});
        const CliParseResult ae_result = try_parse_args(ae.argc(), ae.argv());
        REQUIRE(ae_result.ok);
        REQUIRE(ae_result.args.game_version == "AE");
        REQUIRE(ae_result.args.game_version_was_explicit);

        ArgvBuilder invalid({"classic-cli", "--game-version", "FutureVersion"});
        const CliParseResult rejected = try_parse_args(invalid.argc(), invalid.argv());
        REQUIRE_FALSE(rejected.ok);
        REQUIRE(rejected.exit_code != 0);
    }

    SECTION("--unsolved-logs-destination delegates absoluteness to core cross-platform rule") {
        for (const std::string& valid_path : {
                 std::string("C:/CLASSIC/Unsolved"),
                 std::string("D:\\CLASSIC\\Unsolved"),
                 std::string("\\\\server\\share\\Unsolved"),
                 std::string("/home/deck/.local/share/Steam/steamapps/compatdata/377160/pfx/drive_c/Unsolved"),
             }) {
            ArgvBuilder ab({"classic-cli", "--unsolved-logs-destination", valid_path});
            const CliParseResult result = try_parse_args(ab.argc(), ab.argv());
            REQUIRE(result.ok);
            REQUIRE(result.args.unsolved_logs_destination == valid_path);
        }

        for (const std::string& invalid_path : {
                 std::string("relative/unsolved"),
                 std::string("C:relative/unsolved"),
                 std::string("\\rooted\\without\\drive"),
                 std::string("   "),
             }) {
            ArgvBuilder ab({"classic-cli", "--unsolved-logs-destination", invalid_path});
            const CliParseResult result = try_parse_args(ab.argc(), ab.argv());
            REQUIRE_FALSE(result.ok);
            REQUIRE(result.exit_code != 0);
        }
    }

    SECTION("mutually exclusive flags are rejected cleanly") {
        ArgvBuilder mixed_scan({"classic-cli", "--scan-path", "D:/custom", "C:/logs/crash.log"});
        const CliParseResult scan_conflict = try_parse_args(mixed_scan.argc(), mixed_scan.argv());
        REQUIRE_FALSE(scan_conflict.ok);
        REQUIRE(scan_conflict.exit_code == 1);

        ArgvBuilder mixed_dest({"classic-cli", "--unsolved-logs-destination", "D:/Unsolved",
                                "--reset-unsolved-logs-destination"});
        const CliParseResult dest_conflict = try_parse_args(mixed_dest.argc(), mixed_dest.argv());
        REQUIRE_FALSE(dest_conflict.ok);
        REQUIRE(dest_conflict.exit_code == 1);
    }
}
