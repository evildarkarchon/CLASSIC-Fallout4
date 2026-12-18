// SPDX-License-Identifier: MIT
//
// Catch2 bridge, policy, and presentation tests for the YAML Data Update Channel.
//
// Exercises the deepened first-party `classic::update::*_yaml_data_*` entry
// points across the CXX boundary and verifies CLI presentation, confirmation
// prompt rendering, explicit Installation Root handling, and frozen Vocabulary
// Token exit-code mapping.
//
// Invoke via `classic-cli/build_cli.ps1 -Test` rather than raw ctest — the
// PowerShell wrapper owns the vcpkg + MSVC environment setup.

#include <catch2/catch_test_macros.hpp>

#include "../src/yaml_update.h"

#include "classic_cxx_bridge/update.h"

#include <algorithm>
#include <chrono>
#include <filesystem>
#include <fstream>
#include <sstream>
#include <string>
#include <system_error>
#include <vector>

namespace {

namespace fs = std::filesystem;

struct ScopedCurrentPath {
    explicit ScopedCurrentPath(const fs::path& path) : original(fs::current_path()) {
        fs::current_path(path);
    }

    ~ScopedCurrentPath() {
        std::error_code ec;
        fs::current_path(original, ec);
    }

    fs::path original;
};

fs::path make_disabled_settings_root() {
    const auto unique_suffix =
        std::to_string(std::chrono::steady_clock::now().time_since_epoch().count());
    const fs::path root =
        fs::temp_directory_path() / ("classic-cli-yaml-update-" + unique_suffix);

    fs::create_directories(root / "CLASSIC Data");

    std::ofstream settings(root / "CLASSIC Settings.yaml", std::ios::binary);
    settings << "---\n"
                "CLASSIC_Settings:\n"
                "  Update Check: false\n";
    settings.close();

    return root;
}

classic::update::YamlDataCheckDto make_yaml_check_dto(const char* outcome, const char* severity,
                                                      const char* headline, bool can_apply = false) {
    classic::update::YamlDataCheckDto dto{};
    dto.outcome = outcome;
    dto.severity = severity;
    dto.headline = headline;
    dto.can_apply = can_apply;
    return dto;
}

classic::update::YamlDataApplyDto make_yaml_apply_dto(const char* outcome, const char* severity,
                                                      const char* headline, bool requires_recheck = false) {
    classic::update::YamlDataApplyDto dto{};
    dto.outcome = outcome;
    dto.severity = severity;
    dto.headline = headline;
    dto.requires_recheck = requires_recheck;
    return dto;
}

classic::update::YamlDataRollbackDto make_yaml_rollback_dto(const char* outcome, const char* severity,
                                                            const char* headline) {
    classic::update::YamlDataRollbackDto dto{};
    dto.outcome = outcome;
    dto.severity = severity;
    dto.headline = headline;
    return dto;
}

} // namespace

TEST_CASE("check_yaml_data_updates returns disabled Display Content when enabled=false",
          "[bridge][update][yaml]") {
    const fs::path root = make_disabled_settings_root();
    const auto check = classic::update::check_yaml_data_updates(root.string(), /*enabled=*/false);

    std::error_code ec;
    fs::remove_all(root, ec);

    REQUIRE(std::string(check.outcome) == "disabled");
    REQUIRE(std::string(check.severity) == "notice");
    REQUIRE_FALSE(std::string(check.headline).empty());
    REQUIRE_FALSE(check.detail_lines.empty());
    REQUIRE(check.compatible_files.empty());
    REQUIRE(check.incompatible_files.empty());
    REQUIRE(std::string(check.upgrade_notice).empty());
    REQUIRE_FALSE(check.can_apply);
    REQUIRE(std::string(check.approval.release_tag).empty());
    REQUIRE(check.approval.files.empty());
    REQUIRE(std::string(check.apply_confirmation.title).empty());
}

TEST_CASE("check_yaml_data_updates rejects empty installation_root before transport",
          "[bridge][update][yaml]") {
    const auto check = classic::update::check_yaml_data_updates("", /*enabled=*/true);

    REQUIRE(std::string(check.outcome) == "failed");
    REQUIRE(std::string(check.severity) == "failure");
    REQUIRE_FALSE(std::string(check.headline).empty());
    REQUIRE_FALSE(check.can_apply);
}

TEST_CASE("apply_yaml_data_updates refuses when enabled=false without installing",
          "[bridge][update][yaml]") {
    const fs::path root = make_disabled_settings_root();

    classic::update::YamlDataUpdateApprovalDto approval{};
    approval.release_tag = "yaml-data-v-test";
    classic::update::YamlApprovedFileDto file{};
    file.name = "CLASSIC Main.yaml";
    file.sha256 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    approval.files.push_back(std::move(file));

    const auto apply = classic::update::apply_yaml_data_updates(root.string(), /*enabled=*/false, approval);

    std::error_code ec;
    fs::remove_all(root, ec);

    REQUIRE(std::string(apply.outcome) == "disabled");
    REQUIRE(std::string(apply.severity) == "notice");
    REQUIRE_FALSE(std::string(apply.headline).empty());
    REQUIRE(apply.installed_lines.empty());
    REQUIRE(apply.failed_lines.empty());
    REQUIRE_FALSE(apply.requires_recheck);
}

TEST_CASE("apply_yaml_data_updates rejects malformed approval and empty root before transport",
          "[bridge][update][yaml]") {
    SECTION("malformed empty approval returns failed without transport") {
        classic::update::YamlDataUpdateApprovalDto empty_approval{};
        const auto apply = classic::update::apply_yaml_data_updates("C:/nonexistent", /*enabled=*/true, empty_approval);

        REQUIRE(std::string(apply.outcome) == "failed");
        REQUIRE(std::string(apply.severity) == "failure");
        REQUIRE_FALSE(std::string(apply.headline).empty());
        REQUIRE(apply.installed_lines.empty());
        REQUIRE(apply.failed_lines.empty());
    }

    SECTION("empty installation_root returns failed before transport") {
        classic::update::YamlDataUpdateApprovalDto approval{};
        approval.release_tag = "yaml-data-v-test";
        classic::update::YamlApprovedFileDto file{};
        file.name = "CLASSIC Main.yaml";
        file.sha256 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        approval.files.push_back(std::move(file));

        const auto apply = classic::update::apply_yaml_data_updates("", /*enabled=*/true, approval);

        REQUIRE(std::string(apply.outcome) == "failed");
        REQUIRE(std::string(apply.severity) == "failure");
        REQUIRE_FALSE(std::string(apply.headline).empty());
    }
}

TEST_CASE("rollback_yaml_data_updates executes synchronously and covers first-party shippable files",
          "[bridge][update][yaml]") {
    const fs::path root = make_disabled_settings_root();
    {
        const ScopedCurrentPath cwd(root);
        const auto rollback = classic::update::rollback_yaml_data_updates();
        const std::string outcome(rollback.outcome);

        REQUIRE((outcome == "rolled_back" || outcome == "no_previous_version" ||
                 outcome == "partial_failure" || outcome == "failed"));
        REQUIRE_FALSE(std::string(rollback.headline).empty());

        std::string combined_details;
        for (const auto& line : rollback.detail_lines) {
            combined_details += std::string(line);
            combined_details.push_back('\n');
        }
        REQUIRE(combined_details.find("CLASSIC Main.yaml") != std::string::npos);
        REQUIRE(combined_details.find("CLASSIC Fallout4.yaml") != std::string::npos);
    }

    std::error_code ec;
    fs::remove_all(root, ec);
}

TEST_CASE("yaml_data_rollback_confirmation returns core-owned confirmation Display Content",
          "[bridge][update][yaml]") {
    const auto confirmation = classic::update::yaml_data_rollback_confirmation();

    REQUIRE_FALSE(std::string(confirmation.title).empty());
    REQUIRE_FALSE(std::string(confirmation.summary).empty());
    REQUIRE_FALSE(confirmation.detail_lines.empty());
}

TEST_CASE("run_check_yaml_updates reports disabled setting without failing",
          "[cli][update][yaml]") {
    const fs::path root = make_disabled_settings_root();
    int exit_code = -1;
    {
        const ScopedCurrentPath cwd(root);
        exit_code = run_check_yaml_updates(CliArgs{});
    }

    std::error_code ec;
    fs::remove_all(root, ec);

    REQUIRE(exit_code == 0);
}

TEST_CASE("run_apply_yaml_updates fails when updates are disabled in settings",
          "[cli][update][yaml]") {
    const fs::path root = make_disabled_settings_root();
    int exit_code = -1;
    {
        const ScopedCurrentPath cwd(root);
        exit_code = run_apply_yaml_updates(CliArgs{});
    }

    std::error_code ec;
    fs::remove_all(root, ec);

    REQUIRE(exit_code == 1);
}

TEST_CASE("present_yaml_data_check maps frozen outcome tokens and renders Display Content verbatim",
          "[cli][update][yaml]") {
    SECTION("disabled exits 0 on stdout and prints headline and detail lines") {
        auto dto = make_yaml_check_dto("disabled", "notice", "YAML Data update check is disabled in User Settings.");
        dto.detail_lines.push_back("Enable Update Check in User Settings.");

        const auto presentation = present_yaml_data_check(dto);
        REQUIRE(presentation.exit_code == 0);
        REQUIRE(presentation.lines.size() == 2u);
        REQUIRE_FALSE(presentation.lines[0].error);
        REQUIRE(presentation.lines[0].text == "YAML Data update check is disabled in User Settings.");
        REQUIRE_FALSE(presentation.lines[1].error);
        REQUIRE(presentation.lines[1].text == "Enable Update Check in User Settings.");
        REQUIRE(yaml_apply_precheck_exit_code(dto) == 1);
    }

    SECTION("up_to_date exits 0 on stdout and allows apply precheck exit 0") {
        auto dto = make_yaml_check_dto("up_to_date", "warning",
                                       "Installed YAML Data is current for this CLASSIC build, but release yaml-data-v2 advertises 1 incompatible file.");
        dto.incompatible_files.push_back("CLASSIC Future.yaml — schema 2.0 unsupported");
        dto.upgrade_notice = "Upgrade CLASSIC to consume the newer YAML Data.";

        const auto presentation = present_yaml_data_check(dto);
        REQUIRE(presentation.exit_code == 0);
        REQUIRE(presentation.lines.size() == 3u);
        REQUIRE_FALSE(presentation.lines[0].error);
        REQUIRE(presentation.lines[1].text == "  - CLASSIC Future.yaml — schema 2.0 unsupported");
        REQUIRE(presentation.lines[2].text == "Upgrade CLASSIC to consume the newer YAML Data.");
        REQUIRE(yaml_apply_precheck_exit_code(dto) == 0);
    }

    SECTION("update_available exits 0 on stdout and renders compatible, incompatible, and upgrade notice") {
        auto dto = make_yaml_check_dto("update_available", "notice",
                                       "1 compatible YAML Data file available in release yaml-data-v2.", true);
        dto.compatible_files.push_back("CLASSIC Main.yaml (schema 1.0, 128 bytes)");
        dto.incompatible_files.push_back("CLASSIC Future.yaml — schema 2.0 unsupported");
        dto.upgrade_notice = "Release yaml-data-v2 also includes 1 incompatible file.";

        const auto presentation = present_yaml_data_check(dto);
        REQUIRE(presentation.exit_code == 0);
        REQUIRE(presentation.lines.size() == 4u);
        REQUIRE_FALSE(presentation.lines[0].error);
        REQUIRE(presentation.lines[0].text == "1 compatible YAML Data file available in release yaml-data-v2.");
        REQUIRE(presentation.lines[1].text == "  - CLASSIC Main.yaml (schema 1.0, 128 bytes)");
        REQUIRE(presentation.lines[2].text == "  - CLASSIC Future.yaml — schema 2.0 unsupported");
        REQUIRE(presentation.lines[3].text == "Release yaml-data-v2 also includes 1 incompatible file.");
    }

    SECTION("unknown, failed, and unrecognized outcomes exit 1 on stderr") {
        const auto unknown_dto = make_yaml_check_dto("unknown", "warning", "YAML Data update status is unknown.");
        const auto p_unknown = present_yaml_data_check(unknown_dto);
        REQUIRE(p_unknown.exit_code == 1);
        REQUIRE(p_unknown.lines.size() == 1u);
        REQUIRE(p_unknown.lines[0].error);
        REQUIRE(yaml_apply_precheck_exit_code(unknown_dto) == 1);

        const auto failed_dto = make_yaml_check_dto("failed", "failure", "YAML Data update check failed: timeout");
        const auto p_failed = present_yaml_data_check(failed_dto);
        REQUIRE(p_failed.exit_code == 1);
        REQUIRE(p_failed.lines.size() == 1u);
        REQUIRE(p_failed.lines[0].error);
        REQUIRE(yaml_apply_precheck_exit_code(failed_dto) == 1);

        const auto unrecognized_dto = make_yaml_check_dto("future_check", "warning", "");
        const auto p_unrecognized = present_yaml_data_check(unrecognized_dto);
        REQUIRE(p_unrecognized.exit_code == 1);
        REQUIRE(p_unrecognized.lines.size() == 1u);
        REQUIRE(p_unrecognized.lines[0].error);
        REQUIRE(p_unrecognized.lines[0].text.find("future_check") != std::string::npos);
    }
}

TEST_CASE("confirm_yaml_apply_prompt renders core confirmation Display Content before [y/N]: prompt",
          "[cli][update][yaml]") {
    classic::update::YamlOperationConfirmationDto confirmation{};
    confirmation.title = "Apply YAML Data Updates";
    confirmation.summary = "Download and install 1 approved YAML Data file from release yaml-data-v2?";
    confirmation.detail_lines.push_back("Previously installed copies are retained for one-step rollback.");
    confirmation.detail_lines.push_back("CLASSIC Main.yaml");

    SECTION("accepts yes input") {
        std::istringstream input("y\n");
        std::ostringstream output;

        REQUIRE(confirm_yaml_apply_prompt(confirmation, input, output));
        const std::string rendered = output.str();
        REQUIRE(rendered.find("Apply YAML Data Updates\n") != std::string::npos);
        REQUIRE(rendered.find("Download and install 1 approved YAML Data file from release yaml-data-v2?\n") !=
                std::string::npos);
        REQUIRE(rendered.find("  Previously installed copies are retained for one-step rollback.\n") !=
                std::string::npos);
        REQUIRE(rendered.find("  CLASSIC Main.yaml\n") != std::string::npos);
        REQUIRE(rendered.ends_with("[y/N]: "));
    }

    SECTION("declines non-yes and EOF inputs") {
        std::istringstream no_input("n\n");
        std::ostringstream no_output;
        REQUIRE_FALSE(confirm_yaml_apply_prompt(confirmation, no_input, no_output));

        std::istringstream eof_input("");
        std::ostringstream eof_output;
        REQUIRE_FALSE(confirm_yaml_apply_prompt(confirmation, eof_input, eof_output));
    }
}

TEST_CASE("present_yaml_data_apply maps frozen outcome tokens and renders verbatim lines",
          "[cli][update][yaml]") {
    SECTION("installed and no_changes exit 0 on stdout") {
        auto installed = make_yaml_apply_dto("installed", "success", "Installed 1 YAML Data file.");
        installed.installed_lines.push_back("CLASSIC Main.yaml (schema 1.0, previous copy retained)");

        const auto p_installed = present_yaml_data_apply(installed);
        REQUIRE(p_installed.exit_code == 0);
        REQUIRE(p_installed.lines.size() == 2u);
        REQUIRE_FALSE(p_installed.lines[0].error);
        REQUIRE(p_installed.lines[0].text == "Installed 1 YAML Data file.");
        REQUIRE_FALSE(p_installed.lines[1].error);
        REQUIRE(p_installed.lines[1].text == "  - CLASSIC Main.yaml (schema 1.0, previous copy retained)");

        const auto no_changes =
            make_yaml_apply_dto("no_changes", "info", "No compatible YAML Data updates were installed.");
        const auto p_no_changes = present_yaml_data_apply(no_changes);
        REQUIRE(p_no_changes.exit_code == 0);
        REQUIRE(p_no_changes.lines.size() == 1u);
        REQUIRE_FALSE(p_no_changes.lines[0].error);
    }

    SECTION("partial_failure, failed, disabled, stale_approval, and unrecognized exit 1") {
        auto partial = make_yaml_apply_dto("partial_failure", "warning", "Installed 1 YAML Data file; 1 failed.");
        partial.installed_lines.push_back("CLASSIC Main.yaml (schema 1.0)");
        partial.failed_lines.push_back("CLASSIC Fallout4.yaml: checksum mismatch");

        const auto p_partial = present_yaml_data_apply(partial);
        REQUIRE(p_partial.exit_code == 1);
        REQUIRE(p_partial.lines.size() == 3u);
        REQUIRE(p_partial.lines[0].error);
        REQUIRE_FALSE(p_partial.lines[1].error);
        REQUIRE(p_partial.lines[1].text == "  - CLASSIC Main.yaml (schema 1.0)");
        REQUIRE(p_partial.lines[2].error);
        REQUIRE(p_partial.lines[2].text == "  - CLASSIC Fallout4.yaml: checksum mismatch");

        for (const char* failing_outcome : {"failed", "disabled", "stale_approval", "future_apply"}) {
            auto dto = make_yaml_apply_dto(failing_outcome, "failure", "Apply did not succeed.");
            dto.detail_lines.push_back("Re-run check before retrying.");
            const auto presentation = present_yaml_data_apply(dto);
            REQUIRE(presentation.exit_code == 1);
            REQUIRE(presentation.lines.size() == 2u);
            REQUIRE(presentation.lines[0].error);
            REQUIRE(presentation.lines[1].error);
        }
    }
}

TEST_CASE("present_yaml_data_rollback maps frozen outcome tokens and renders verbatim lines",
          "[cli][update][yaml]") {
    SECTION("rolled_back and no_previous_version exit 0 on stdout") {
        auto rolled_back = make_yaml_rollback_dto("rolled_back", "success", "Rolled back 1 YAML Data file.");
        rolled_back.detail_lines.push_back("Rolled back CLASSIC Main.yaml.");

        const auto p_rolled = present_yaml_data_rollback(rolled_back);
        REQUIRE(p_rolled.exit_code == 0);
        REQUIRE(p_rolled.lines.size() == 2u);
        REQUIRE_FALSE(p_rolled.lines[0].error);
        REQUIRE(p_rolled.lines[0].text == "Rolled back 1 YAML Data file.");
        REQUIRE_FALSE(p_rolled.lines[1].error);
        REQUIRE(p_rolled.lines[1].text == "Rolled back CLASSIC Main.yaml.");

        auto none = make_yaml_rollback_dto("no_previous_version", "info",
                                           "No previous YAML Data version available to roll back.");
        none.detail_lines.push_back("No previous version for CLASSIC Main.yaml.");
        const auto p_none = present_yaml_data_rollback(none);
        REQUIRE(p_none.exit_code == 0);
        REQUIRE(p_none.lines.size() == 2u);
        REQUIRE_FALSE(p_none.lines[0].error);
        REQUIRE_FALSE(p_none.lines[1].error);
    }

    SECTION("partial_failure, failed, and unrecognized exit 1 on stderr") {
        for (const char* failing_outcome : {"partial_failure", "failed", "future_rollback"}) {
            auto dto = make_yaml_rollback_dto(failing_outcome, "failure", "YAML Data rollback failed for 1 file.");
            dto.detail_lines.push_back("Failed to roll back CLASSIC Main.yaml: access denied");

            const auto presentation = present_yaml_data_rollback(dto);
            REQUIRE(presentation.exit_code == 1);
            REQUIRE(presentation.lines.size() == 2u);
            REQUIRE(presentation.lines[0].error);
            REQUIRE(presentation.lines[1].error);
        }
    }
}
