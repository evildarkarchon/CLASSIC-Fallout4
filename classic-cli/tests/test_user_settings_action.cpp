// SPDX-License-Identifier: MIT
//
// Catch2 bridge tests for the native User Settings commit action.

#include <catch2/catch_test_macros.hpp>

#include "../src/user_settings_action.h"

#include "classic_cxx_bridge/settings.h"

#include <chrono>
#include <filesystem>
#include <fstream>
#include <string>

namespace {

namespace fs = std::filesystem;

/// Creates a unique CLASSIC root with unknown and compatibility-alias content.
fs::path make_settings_root() {
    const auto suffix = std::to_string(std::chrono::steady_clock::now().time_since_epoch().count());
    const fs::path root = fs::temp_directory_path() / ("classic-cli-user-settings-" + suffix);
    fs::create_directories(root);
    std::ofstream settings(root / "CLASSIC Settings.yaml", std::ios::binary);
    settings << "schema_version: \"1.0\"\n"
                "CLASSIC_Settings:\n"
                "  Custom Scan Folder: E:/Legacy Alias\n"
                "ThirdPartyPlugin:\n"
                "  enabled: true\n";
    settings.close();
    return root;
}

/// Creates a first-run CLASSIC root without a User Settings document.
fs::path make_missing_settings_root() {
    const auto suffix = std::to_string(std::chrono::steady_clock::now().time_since_epoch().count());
    const fs::path root = fs::temp_directory_path() / ("classic-cli-missing-settings-" + suffix);
    fs::create_directories(root);
    return root;
}

} // namespace

TEST_CASE("native destination action commits and resets through typed User Settings", "[bridge][settings][commit]") {
    const fs::path root = make_settings_root();
    CliArgs set_args{};
    set_args.unsolved_logs_destination = "D:/CLASSIC/Unsolved";

    REQUIRE(persist_unsolved_logs_destination_option(set_args, root.string()));
    auto set_snapshot = classic::settings::user_settings_open_gui_settings(root.string()).crash_log_scan;
    REQUIRE(set_snapshot.has_unsolved_logs_destination);
    REQUIRE(std::string(set_snapshot.unsolved_logs_destination) == "D:/CLASSIC/Unsolved");

    CliArgs reset_args{};
    reset_args.reset_unsolved_logs_destination = true;
    REQUIRE(persist_unsolved_logs_destination_option(reset_args, root.string()));
    auto reset_snapshot = classic::settings::user_settings_open_gui_settings(root.string()).crash_log_scan;
    REQUIRE_FALSE(reset_snapshot.has_unsolved_logs_destination);

    std::ifstream persisted(root / "CLASSIC Settings.yaml", std::ios::binary);
    const std::string content((std::istreambuf_iterator<char>(persisted)), std::istreambuf_iterator<char>());
    REQUIRE(content.find("Custom Scan Folder") != std::string::npos);
    REQUIRE(content.find("ThirdPartyPlugin") != std::string::npos);

    std::error_code ec;
    fs::remove_all(root, ec);
}

TEST_CASE("native destination action explicitly bootstraps missing User Settings", "[bridge][settings][commit]") {
    const fs::path root = make_missing_settings_root();
    CliArgs args{};
    args.unsolved_logs_destination = "D:/CLASSIC/First Run Unsolved";

    REQUIRE(persist_unsolved_logs_destination_option(args, root.string()));

    const auto snapshot = classic::settings::user_settings_open_gui_settings(root.string());
    REQUIRE(std::string(snapshot.classification) == "current");
    REQUIRE(snapshot.crash_log_scan.has_unsolved_logs_destination);
    REQUIRE(std::string(snapshot.crash_log_scan.unsolved_logs_destination) == "D:/CLASSIC/First Run Unsolved");

    std::error_code ec;
    fs::remove_all(root, ec);
}

TEST_CASE("native destination action rejects invalid paths, untrusted bases, and operational failures",
          "[bridge][settings][commit]") {
    SECTION("relative destination path is rejected without creating settings or lock files") {
        const fs::path root = make_missing_settings_root();
        CliArgs args{};
        args.unsolved_logs_destination = "relative/unsolved";

        REQUIRE_FALSE(persist_unsolved_logs_destination_option(args, root.string()));
        REQUIRE_FALSE(fs::exists(root / "CLASSIC Settings.yaml"));
        REQUIRE_FALSE(fs::exists(root / "CLASSIC Settings.yaml.commit.lock"));

        std::error_code ec;
        fs::remove_all(root, ec);
    }

    SECTION("malformed and migration-required documents are rejected untouched") {
        for (const std::string raw : {
                 std::string("schema_version: \"1.0\"\nCLASSIC_Settings: [\n"),
                 std::string("fcx_mode: true\nupdate_check: false\n"),
             }) {
            const fs::path root = make_missing_settings_root();
            const fs::path settings_path = root / "CLASSIC Settings.yaml";
            {
                std::ofstream out(settings_path, std::ios::binary);
                out << raw;
            }
            CliArgs args{};
            args.unsolved_logs_destination = "D:/CLASSIC/Unsolved";

            REQUIRE_FALSE(persist_unsolved_logs_destination_option(args, root.string()));
            std::ifstream in(settings_path, std::ios::binary);
            const std::string after((std::istreambuf_iterator<char>(in)), std::istreambuf_iterator<char>());
            REQUIRE(after == raw);

            std::error_code ec;
            fs::remove_all(root, ec);
        }
    }

    SECTION("operational lock failure returns false without modifying settings") {
        const fs::path root = make_settings_root();
        fs::create_directory(root / "CLASSIC Settings.yaml.commit.lock");
        CliArgs args{};
        args.unsolved_logs_destination = "D:/CLASSIC/Unsolved";

        REQUIRE_FALSE(persist_unsolved_logs_destination_option(args, root.string()));
        const auto snapshot = classic::settings::user_settings_open_gui_settings(root.string()).crash_log_scan;
        REQUIRE_FALSE(snapshot.has_unsolved_logs_destination);

        std::error_code ec;
        fs::remove_all(root, ec);
    }
}

TEST_CASE("CLI silent migration never bootstraps a missing User Settings document", "[bridge][settings][migration]") {
    const fs::path root = make_missing_settings_root();

    migrate_user_settings_silently(root.string());

    REQUIRE_FALSE(fs::exists(root / "CLASSIC Settings.yaml"));

    std::error_code ec;
    fs::remove_all(root, ec);
}
