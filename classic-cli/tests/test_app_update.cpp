// SPDX-License-Identifier: MIT
//
// Catch2 policy, presentation, and bridge tests for the native CLI app-update path.

#include <catch2/catch_test_macros.hpp>

#include "../src/app_update.h"

#include "classic_cxx_bridge/update.h"

#include <chrono>
#include <filesystem>
#include <fstream>
#include <string>
#include <system_error>

namespace {

namespace fs = std::filesystem;

struct ScopedCurrentPath {
    /// Switches the process working directory for one policy-check scope.
    explicit ScopedCurrentPath(const fs::path& path) : original(fs::current_path()) {
        fs::current_path(path);
    }

    /// Restores the original directory without allowing cleanup to throw.
    ~ScopedCurrentPath() {
        std::error_code ec;
        // Destructors cannot safely surface a current-directory cleanup failure.
        fs::current_path(original, ec);
    }

    fs::path original;
};

/// Creates an isolated CLASSIC root containing the requested User Settings YAML.
fs::path make_settings_root(const std::string& settings_yaml) {
    const auto unique_suffix =
        std::to_string(std::chrono::steady_clock::now().time_since_epoch().count());
    const fs::path root =
        fs::temp_directory_path() / ("classic-cli-app-update-" + unique_suffix);
    fs::create_directories(root / "CLASSIC Data");

    std::ofstream settings(root / "CLASSIC Settings.yaml", std::ios::binary);
    settings << settings_yaml;
    settings.close();

    return root;
}

classic::update::AppUpdateCheckDto make_app_check_dto(const char* outcome, const char* severity, const char* label,
                                                      const char* headline) {
    classic::update::AppUpdateCheckDto dto{};
    dto.outcome = outcome;
    dto.severity = severity;
    dto.label = label;
    dto.headline = headline;
    dto.is_actionable = false;
    return dto;
}

} // namespace

TEST_CASE("App update honors disabled typed User Settings before checking the network",
          "[cli][update][app]") {
    const fs::path root = make_settings_root(
        "schema_version: \"1.0\"\n"
        "CLASSIC_Settings:\n"
        "  Update Check: false\n");

    int exit_code = -1;
    {
        const ScopedCurrentPath cwd(root);
        exit_code = run_check_app_update(CliArgs{});
    }

    std::error_code ec;
    fs::remove_all(root, ec);

    // The test target's CLASSIC_CLI_VERSION is deliberately invalid. Reaching
    // the notification bridge would return an error, so success proves the
    // typed preference short-circuited before validation or network access.
    REQUIRE(exit_code == 0);
}

TEST_CASE("App update fails closed for malformed User Settings",
          "[cli][update][app]") {
    const fs::path root = make_settings_root(
        "schema_version: \"1.0\"\n"
        "CLASSIC_Settings:\n"
        "  Update Check: [broken\n");

    int exit_code = -1;
    {
        const ScopedCurrentPath cwd(root);
        exit_code = run_check_app_update(CliArgs{});
    }

    std::error_code ec;
    fs::remove_all(root, ec);

    REQUIRE(exit_code == 0);
}

TEST_CASE("App update rejects an invalid working-directory fallback",
          "[cli][update][app]") {
    const auto unique_suffix =
        std::to_string(std::chrono::steady_clock::now().time_since_epoch().count());
    const fs::path root =
        fs::temp_directory_path() / ("classic-cli-app-update-invalid-" + unique_suffix);
    fs::create_directories(root);

    // The working directory is the only search start, so the build folder this
    // test binary runs from cannot supply a CLASSIC Data match.
    const int exit_code = run_check_app_update(CliArgs{}, CliProcessLocation{"", root.string()});
    const bool settings_created = fs::exists(root / "CLASSIC Settings.yaml");

    std::error_code ec;
    fs::remove_all(root, ec);

    // A folder without CLASSIC Data is not an installation: the check fails
    // with "CLASSIC Data not found" instead of quietly reporting a disabled
    // policy, and never reaches User Settings or the notification pipeline.
    REQUIRE(exit_code == kCliInstallationRootNotFoundExitCode);
    REQUIRE_FALSE(settings_created);
}

TEST_CASE("CXX check_app_updates rejects an invalid installed semver before transport",
          "[bridge][update][app]") {
    const auto check = classic::update::check_app_updates("invalid");

    REQUIRE(std::string(check.outcome) == "failed");
    REQUIRE(std::string(check.severity) == "failure");
    REQUIRE_FALSE(std::string(check.label).empty());
    REQUIRE(std::string(check.headline).rfind("Update check failed: ", 0) == 0);
    REQUIRE(std::string(check.headline).find("invalid") != std::string::npos);
    REQUIRE(check.detail_lines.empty());
    REQUIRE(std::string(check.cta_url).empty());
    REQUIRE_FALSE(check.is_actionable);

    const auto presentation = present_app_update_check(check);
    REQUIRE(presentation.exit_code == 1);
    REQUIRE(presentation.lines.size() == 1u);
    REQUIRE(presentation.lines[0].error);
    REQUIRE(presentation.lines[0].text == std::string(check.headline));
}

TEST_CASE("present_app_update_check maps frozen outcome tokens and renders Display Content verbatim",
          "[cli][update][app]") {
    SECTION("up_to_date exits 0 on stdout and suppresses CTA when not actionable") {
        auto dto = make_app_check_dto("up_to_date", "success", "Up to date", "You are up to date");
        dto.cta_url = "https://github.com/evildarkarchon/CLASSIC-Fallout4/releases";
        dto.is_actionable = false;

        const auto presentation = present_app_update_check(dto);
        REQUIRE(presentation.exit_code == 0);
        REQUIRE(presentation.lines.size() == 1u);
        REQUIRE_FALSE(presentation.lines[0].error);
        REQUIRE(presentation.lines[0].text == "You are up to date");
    }

    SECTION("update_available exits 0 on stdout and prints verbatim detail lines and See CTA") {
        auto dto = make_app_check_dto("update_available", "notice", "Update available",
                                      "Update available: v9.3.0 — Maintenance release");
        dto.detail_lines.push_back("Bug fixes and updated databases.");
        dto.cta_url = "https://github.com/evildarkarchon/CLASSIC-Fallout4/releases/tag/v9.3.0";
        dto.is_actionable = true;

        const auto presentation = present_app_update_check(dto);
        REQUIRE(presentation.exit_code == 0);
        REQUIRE(presentation.lines.size() == 3u);
        REQUIRE_FALSE(presentation.lines[0].error);
        REQUIRE(presentation.lines[0].text == "Update available: v9.3.0 — Maintenance release");
        REQUIRE_FALSE(presentation.lines[1].error);
        REQUIRE(presentation.lines[1].text == "Bug fixes and updated databases.");
        REQUIRE_FALSE(presentation.lines[2].error);
        REQUIRE(presentation.lines[2].text ==
                "See: https://github.com/evildarkarchon/CLASSIC-Fallout4/releases/tag/v9.3.0");
    }

    SECTION("deprecated_client exits 0 on stdout with verbatim guidance and See CTA") {
        auto dto = make_app_check_dto("deprecated_client", "warning", "Client deprecated",
                                      "Client deprecated (min v9.0.0); upgrade to v9.3.0");
        dto.detail_lines.push_back("Upgrade to v9.3.0 to continue receiving support.");
        dto.cta_url = "https://github.com/evildarkarchon/CLASSIC-Fallout4/releases";
        dto.is_actionable = true;

        const auto presentation = present_app_update_check(dto);
        REQUIRE(presentation.exit_code == 0);
        REQUIRE(presentation.lines.size() == 3u);
        REQUIRE_FALSE(presentation.lines[0].error);
        REQUIRE(presentation.lines[0].text == "Client deprecated (min v9.0.0); upgrade to v9.3.0");
        REQUIRE_FALSE(presentation.lines[1].error);
        REQUIRE(presentation.lines[1].text == "Upgrade to v9.3.0 to continue receiving support.");
        REQUIRE_FALSE(presentation.lines[2].error);
        REQUIRE(presentation.lines[2].text == "See: https://github.com/evildarkarchon/CLASSIC-Fallout4/releases");
    }

    SECTION("not_published exits 0 on stdout") {
        const auto dto = make_app_check_dto("not_published", "info", "Not published",
                                            "No update information available");

        const auto presentation = present_app_update_check(dto);
        REQUIRE(presentation.exit_code == 0);
        REQUIRE(presentation.lines.size() == 1u);
        REQUIRE_FALSE(presentation.lines[0].error);
        REQUIRE(presentation.lines[0].text == "No update information available");
    }

    SECTION("unknown exits 1 on stderr") {
        const auto dto = make_app_check_dto("unknown", "warning", "Unknown status",
                                            "Update check returned unknown status: unsupported version");

        const auto presentation = present_app_update_check(dto);
        REQUIRE(presentation.exit_code == 1);
        REQUIRE(presentation.lines.size() == 1u);
        REQUIRE(presentation.lines[0].error);
        REQUIRE(presentation.lines[0].text == "Update check returned unknown status: unsupported version");
    }

    SECTION("failed exits 1 on stderr") {
        const auto dto = make_app_check_dto("failed", "failure", "Update check failed",
                                            "Update check failed: timeout");

        const auto presentation = present_app_update_check(dto);
        REQUIRE(presentation.exit_code == 1);
        REQUIRE(presentation.lines.size() == 1u);
        REQUIRE(presentation.lines[0].error);
        REQUIRE(presentation.lines[0].text == "Update check failed: timeout");
    }

    SECTION("unrecognized outcome token exits 1 on stderr") {
        const auto with_headline =
            make_app_check_dto("future_outcome", "warning", "Future", "Future channel status");
        const auto p1 = present_app_update_check(with_headline);
        REQUIRE(p1.exit_code == 1);
        REQUIRE(p1.lines.size() == 1u);
        REQUIRE(p1.lines[0].error);
        REQUIRE(p1.lines[0].text == "Future channel status");

        const auto empty_headline = make_app_check_dto("future_outcome", "warning", "", "");
        const auto p2 = present_app_update_check(empty_headline);
        REQUIRE(p2.exit_code == 1);
        REQUIRE(p2.lines.size() == 1u);
        REQUIRE(p2.lines[0].error);
        REQUIRE(p2.lines[0].text.find("future_outcome") != std::string::npos);
    }
}
