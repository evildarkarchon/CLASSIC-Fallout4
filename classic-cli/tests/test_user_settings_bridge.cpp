// SPDX-License-Identifier: MIT
//
// Standalone Catch2 bridge tests for the CXX User Settings surface:
//   - user-settings.defaults (`user_settings_gui_published_defaults`)
//   - user-settings.startup (`user_settings_prepare_interactive_startup`)
//   - user-settings.open (`user_settings_open_gui_settings`, `user_settings_open_update_preferences`)
//   - user-settings.update (`user_settings_commit_update`, `user_settings_commit_current`)
//   - user-settings.geometry (`user_settings_commit_frontend_geometry_transition`)

#include <catch2/catch_test_macros.hpp>

#include "bridge_test_helpers.hpp"
#include "rust/cxx.h"
#include "classic_cxx_bridge/settings.h"

#include <filesystem>
#include <string>
#include <string_view>
#include <vector>

namespace {

namespace fs = std::filesystem;
namespace settings = classic::settings;
using classic::bridge_test::TemporaryDirectory;
using classic::bridge_test::read_bytes;
using classic::bridge_test::snapshot_files;
using classic::bridge_test::write_bytes;

/// Collects FormID database rows for `game` from a flattened bridge vector.
std::vector<std::string> formid_rows_for_game(const rust::Vec<settings::FormIdDatabasePathDto>& rows,
                                              std::string_view game) {
    std::vector<std::string> paths;
    for (const auto& row : rows) {
        if (std::string_view(row.game.data(), row.game.size()) == game) {
            paths.emplace_back(row.path);
        }
    }
    return paths;
}

/// Collects regular backup files written under `CLASSIC Backup/User Settings/Migrations`.
std::vector<fs::path> migration_backup_files(const fs::path& root) {
    std::vector<fs::path> backups;
    const auto dir = root / "CLASSIC Backup" / "User Settings" / "Migrations";
    if (!fs::exists(dir)) {
        return backups;
    }
    for (const auto& entry : fs::directory_iterator(dir)) {
        if (entry.is_regular_file()) {
            backups.push_back(entry.path());
        }
    }
    return backups;
}

/// Finds one named tab's geometry entry in a GUI snapshot.
const settings::WindowGeometryDto& window_geometry_for_tab(const settings::GuiSettingsSnapshotDto& snapshot,
                                                           std::string_view tab) {
    for (const auto& geometry : snapshot.frontend_state.window_geometry) {
        if (std::string_view(geometry.tab.data(), geometry.tab.size()) == tab) {
            return geometry;
        }
    }
    FAIL("missing window geometry tab: " << tab);
    return snapshot.frontend_state.window_geometry[0];
}

constexpr std::string_view CANONICAL_CURRENT_NESTED =
    "schema_version: \"1.0\"\n"
    "CLASSIC_Settings:\n"
    "  Managed Game: Fallout 4\n"
    "  Update Check: true\n"
    "  Game Version: auto\n"
    "  FCX Mode: false\n"
    "  Simplify Logs: false\n"
    "  Show Statistics: false\n"
    "  Show FormID Values: false\n"
    "  Move Unsolved Logs: true\n"
    "  Unsolved Logs Destination: null\n"
    "  INI Folder Path: null\n"
    "  MODS Folder Path: null\n"
    "  SCAN Custom Path: null\n"
    "  Audio Notifications: false\n"
    "  Update Source: GitHub\n"
    "  Disable CLI Progress: false\n"
    "  Max Concurrent Scans: 0\n"
    "  FormID Databases:\n"
    "    Fallout4:\n"
    "      - databases/Fallout4 FormIDs.db\n";

constexpr std::string_view VR_SHARED_AND_LEGACY =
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
    "      - databases/Skyrim FormIDs.db\n";

constexpr std::string_view UNKNOWN_ENTRIES =
    "schema_version: \"1.0\"\n"
    "CLASSIC_Settings:\n"
    "  Update Check: true\n"
    "  Future Scan Knob:\n"
    "    mode: careful\n"
    "    weight: 7\n"
    "UI:\n"
    "  window_geometry:\n"
    "    main_tab:\n"
    "      maximized: false\n"
    "      width: 640\n"
    "      height: 500\n"
    "      future_flag: true\n"
    "  community_frontend:\n"
    "    theme: amber\n"
    "ThirdPartyPlugin:\n"
    "  enabled: true\n"
    "  tags:\n"
    "    - alpha\n"
    "    - beta\n";

} // namespace

// ── user-settings.defaults ──────────────────────────────────────────────────

TEST_CASE("CXX user_settings_gui_published_defaults exposes every default value",
          "[bridge][user-settings][defaults]") {
    const auto snapshot = settings::user_settings_gui_published_defaults();

    REQUIRE(std::string(snapshot.classification) == "missing");
    REQUIRE(std::string(snapshot.revision) == "missing");
    REQUIRE(std::string(snapshot.commit_eligibility) == "eligible");
    REQUIRE(snapshot.diagnostics.empty());

    REQUIRE(snapshot.update_preferences.update_check_enabled == true);
    REQUIRE(std::string(snapshot.update_preferences.update_source) == "GitHub");

    REQUIRE_FALSE(snapshot.crash_log_scan.fcx_mode);
    REQUIRE_FALSE(snapshot.crash_log_scan.simplify_logs);
    REQUIRE_FALSE(snapshot.crash_log_scan.show_statistics);
    REQUIRE_FALSE(snapshot.crash_log_scan.formid_value_lookup);
    REQUIRE(snapshot.crash_log_scan.scan_formid_database_paths.empty());
    REQUIRE(snapshot.crash_log_scan.move_unsolved_logs == true);
    REQUIRE_FALSE(snapshot.crash_log_scan.has_unsolved_logs_destination);
    REQUIRE_FALSE(snapshot.crash_log_scan.has_custom_scan_input);
    REQUIRE(std::string(snapshot.crash_log_scan.game_version_selection) == "auto");
    REQUIRE(snapshot.crash_log_scan.max_concurrent_scans == 0u);

    REQUIRE(std::string(snapshot.game_setup.managed_game) == "Fallout4");
    REQUIRE_FALSE(snapshot.game_setup.has_game_root);
    REQUIRE_FALSE(snapshot.game_setup.has_game_executable);
    REQUIRE_FALSE(snapshot.game_setup.has_documents_root);
    REQUIRE_FALSE(snapshot.game_setup.has_mods_root);
    REQUIRE_FALSE(snapshot.game_setup.has_resolved_papyrus_log);
    REQUIRE(std::string(snapshot.game_setup.resolved_papyrus_log).empty());

    REQUIRE(snapshot.frontend_state.auto_switch_after_scan == true);

    const auto& main_tab = window_geometry_for_tab(snapshot, "main_tab");
    REQUIRE_FALSE(main_tab.maximized);
    REQUIRE(main_tab.width == 640u);
    REQUIRE(main_tab.height == 500u);

    const auto& backups_tab = window_geometry_for_tab(snapshot, "backups_tab");
    REQUIRE(backups_tab.width == 750u);
    REQUIRE(backups_tab.height == 580u);

    const auto& articles_tab = window_geometry_for_tab(snapshot, "articles_tab");
    REQUIRE(articles_tab.width == 550u);
    REQUIRE(articles_tab.height == 350u);

    const auto& results_tab = window_geometry_for_tab(snapshot, "results_tab");
    REQUIRE(results_tab.width == 750u);
    REQUIRE(results_tab.height == 450u);
}

// ── user-settings.open ──────────────────────────────────────────────────────

TEST_CASE("CXX user_settings_open reads documents across classifications without mutating disk",
          "[bridge][user-settings][open]") {
    SECTION("canonical current nested document exposes root sha256 revision and CLI update preferences") {
        TemporaryDirectory temp("classic-bridge-settings-open-canonical");
        const auto file = temp.path() / "CLASSIC Settings.yaml";
        write_bytes(file, CANONICAL_CURRENT_NESTED);
        const auto before = snapshot_files(temp.path());

        const auto snapshot = settings::user_settings_open_gui_settings(temp.path().string());
        REQUIRE(std::string(snapshot.classification) == "current");
        REQUIRE(std::string(snapshot.commit_eligibility) == "eligible");
        REQUIRE(std::string(snapshot.revision).rfind("sha256:", 0) == 0);
        REQUIRE(snapshot.diagnostics.empty());
        REQUIRE(snapshot.update_preferences.update_check_enabled);
        REQUIRE(std::string(snapshot.update_preferences.update_source) == "GitHub");
        REQUIRE(formid_rows_for_game(snapshot.crash_log_scan.scan_formid_database_paths, "Fallout4") ==
                std::vector<std::string>{"databases/Fallout4 FormIDs.db"});

        const auto cli_update = settings::user_settings_open_update_preferences(temp.path().string());
        REQUIRE(cli_update.update_check_enabled);
        REQUIRE(std::string(cli_update.update_check_origin) == "document");
        REQUIRE(std::string(cli_update.source_location) == "canonical");
        REQUIRE(std::string(cli_update.classification) == "current");
        REQUIRE(std::string(cli_update.commit_eligibility) == "eligible");
        REQUIRE(cli_update.diagnostics.empty());
        REQUIRE(snapshot_files(temp.path()) == before);
    }

    SECTION("Fallout 4 VR projects shared then legacy scan FormID database rows") {
        TemporaryDirectory temp("classic-bridge-settings-open-vr");
        write_bytes(temp.path() / "CLASSIC Settings.yaml", VR_SHARED_AND_LEGACY);
        const auto before = snapshot_files(temp.path());

        const auto snapshot = settings::user_settings_open_gui_settings(temp.path().string());

        REQUIRE(formid_rows_for_game(snapshot.crash_log_scan.scan_formid_database_paths, "Fallout4VR") ==
                std::vector<std::string>{"databases/Fallout4 FormIDs.db", "databases/Shared Extra FormIDs.db",
                                         "databases/Legacy VR FormIDs.db"});
        REQUIRE(snapshot_files(temp.path()) == before);
    }

    SECTION("previous settings location under CLASSIC Data and flat legacy documents require migration") {
        TemporaryDirectory temp("classic-bridge-settings-open-previous");
        const auto legacy = temp.path() / "CLASSIC Data" / "CLASSIC Settings.yaml";
        write_bytes(legacy,
                    "CLASSIC_Settings:\n"
                    "  Managed Game: Fallout 4\n"
                    "  Update Check: false\n"
                    "  FCX Mode: true\n");
        const auto before = snapshot_files(temp.path());

        const auto snapshot = settings::user_settings_open_gui_settings(temp.path().string());
        REQUIRE(std::string(snapshot.classification) == "unversioned");
        REQUIRE(std::string(snapshot.commit_eligibility) == "requires_migration");
        const auto legacy_update = settings::user_settings_open_update_preferences(temp.path().string());
        REQUIRE_FALSE(legacy_update.update_check_enabled);
        REQUIRE(std::string(legacy_update.update_check_origin) == "document");
        REQUIRE(std::string(legacy_update.source_location) == "legacy");
        REQUIRE(std::string(legacy_update.classification) == "unversioned");
        REQUIRE(std::string(legacy_update.commit_eligibility) == "requires_migration");
        REQUIRE(snapshot_files(temp.path()) == before);

        TemporaryDirectory flat_temp("classic-bridge-settings-open-flat");
        write_bytes(flat_temp.path() / "CLASSIC Settings.yaml",
                    "fcx_mode: true\n"
                    "update_check: false\n"
                    "game_version: Original\n");
        const auto flat = settings::user_settings_open_gui_settings(flat_temp.path().string());
        REQUIRE(std::string(flat.classification) == "legacy_flat");
        REQUIRE(std::string(flat.commit_eligibility) == "requires_migration");
        const auto flat_update = settings::user_settings_open_update_preferences(flat_temp.path().string());
        REQUIRE_FALSE(flat_update.update_check_enabled);
        REQUIRE(std::string(flat_update.update_check_origin) == "document");
        REQUIRE(std::string(flat_update.source_location) == "canonical");
        REQUIRE(std::string(flat_update.classification) == "legacy_flat");
        REQUIRE(std::string(flat_update.commit_eligibility) == "requires_migration");
    }

    SECTION("missing document returns missing revision and creates nothing") {
        TemporaryDirectory temp("classic-bridge-settings-open-missing");

        const auto snapshot = settings::user_settings_open_gui_settings(temp.path().string());
        REQUIRE(std::string(snapshot.classification) == "missing");
        REQUIRE(std::string(snapshot.revision) == "missing");
        REQUIRE(std::string(snapshot.commit_eligibility) == "eligible");
        REQUIRE(snapshot.diagnostics.empty());

        const auto cli_update = settings::user_settings_open_update_preferences(temp.path().string());
        REQUIRE(cli_update.update_check_enabled);
        REQUIRE(std::string(cli_update.update_check_origin) == "default");
        REQUIRE(std::string(cli_update.source_location) == "missing");
        REQUIRE(std::string(cli_update.classification) == "missing");
        REQUIRE(std::string(cli_update.commit_eligibility) == "eligible");
        REQUIRE(cli_update.diagnostics.empty());
        REQUIRE(snapshot_files(temp.path()).empty());
    }

    SECTION("malformed and newer-major documents fail closed and block commits") {
        TemporaryDirectory temp("classic-bridge-settings-open-degraded");
        write_bytes(temp.path() / "CLASSIC Settings.yaml",
                    "schema_version: \"1.0\"\n"
                    "CLASSIC_Settings:\n"
                    "  Broken: [one, two\n");
        const auto malformed = settings::user_settings_open_gui_settings(temp.path().string());
        REQUIRE(std::string(malformed.classification) == "malformed");
        REQUIRE(std::string(malformed.commit_eligibility) == "blocked_untrusted");
        REQUIRE_FALSE(malformed.update_preferences.update_check_enabled);
        REQUIRE_FALSE(malformed.diagnostics.empty());

        const auto malformed_cli = settings::user_settings_open_update_preferences(temp.path().string());
        REQUIRE_FALSE(malformed_cli.update_check_enabled);
        REQUIRE(std::string(malformed_cli.update_check_origin) == "degraded_fallback");
        REQUIRE(std::string(malformed_cli.source_location) == "canonical");
        REQUIRE(std::string(malformed_cli.classification) == "malformed");
        REQUIRE(std::string(malformed_cli.commit_eligibility) == "blocked_untrusted");
        REQUIRE_FALSE(malformed_cli.diagnostics.empty());

        write_bytes(temp.path() / "CLASSIC Settings.yaml",
                    "schema_version: \"99.0\"\n"
                    "CLASSIC_Settings:\n"
                    "  Update Check: true\n");
        const auto newer = settings::user_settings_open_gui_settings(temp.path().string());
        REQUIRE(std::string(newer.classification) == "future_major");
        REQUIRE(std::string(newer.commit_eligibility) == "blocked_untrusted");
        REQUIRE_FALSE(newer.update_preferences.update_check_enabled);
        REQUIRE_FALSE(newer.diagnostics.empty());

        const auto newer_cli = settings::user_settings_open_update_preferences(temp.path().string());
        REQUIRE_FALSE(newer_cli.update_check_enabled);
        REQUIRE(std::string(newer_cli.update_check_origin) == "degraded_fallback");
        REQUIRE(std::string(newer_cli.source_location) == "canonical");
        REQUIRE(std::string(newer_cli.classification) == "future_major");
        REQUIRE(std::string(newer_cli.commit_eligibility) == "blocked_untrusted");
        REQUIRE_FALSE(newer_cli.diagnostics.empty());
    }

    SECTION("alias-only, canonical-alias conflict, invalid known values, and GUI geometry") {
        TemporaryDirectory temp("classic-bridge-settings-open-compat");

        write_bytes(temp.path() / "CLASSIC Settings.yaml",
                    "schema_version: \"1.0\"\n"
                    "CLASSIC_Settings:\n"
                    "  Custom Scan Folder: E:/Alias Crash Logs\n");
        const auto alias_only = settings::user_settings_open_gui_settings(temp.path().string());
        REQUIRE(alias_only.crash_log_scan.has_custom_scan_input);
        REQUIRE(std::string(alias_only.crash_log_scan.custom_scan_input) == "E:/Alias Crash Logs");

        write_bytes(temp.path() / "CLASSIC Settings.yaml",
                    "schema_version: \"1.0\"\n"
                    "CLASSIC_Settings:\n"
                    "  MODS Folder Path: D:/Canonical Mods\n"
                    "  Staging Mods Folder: E:/Alias Mods\n"
                    "  SCAN Custom Path: D:/Canonical Crash Logs\n"
                    "  Custom Scan Folder: E:/Alias Crash Logs\n");
        const auto conflict = settings::user_settings_open_gui_settings(temp.path().string());
        REQUIRE(std::string(conflict.crash_log_scan.custom_scan_input) == "D:/Canonical Crash Logs");
        REQUIRE(conflict.game_setup.has_mods_root);
        REQUIRE(std::string(conflict.game_setup.mods_root) == "D:/Canonical Mods");

        write_bytes(temp.path() / "CLASSIC Settings.yaml",
                    "schema_version: \"1.0\"\n"
                    "UI:\n"
                    "  window_geometry:\n"
                    "    main_tab:\n"
                    "      maximized: false\n"
                    "      width: 705\n"
                    "      height: 641\n"
                    "    results_tab:\n"
                    "      maximized: true\n"
                    "      width: 750\n"
                    "      height: 450\n");
        const auto geom = settings::user_settings_open_gui_settings(temp.path().string());
        const auto& main_tab = window_geometry_for_tab(geom, "main_tab");
        REQUIRE(main_tab.width == 705u);
        REQUIRE(main_tab.height == 641u);
        REQUIRE(window_geometry_for_tab(geom, "results_tab").maximized);
    }
}

// ── user-settings.update ────────────────────────────────────────────────────

TEST_CASE("CXX user_settings_commit_update enforces validation, revision conflicts, bootstrap, and preservation",
          "[bridge][user-settings][update]") {
    SECTION("commit_update applies every behavioral field kind in one update") {
        TemporaryDirectory temp("classic-bridge-settings-commit-all");
        write_bytes(temp.path() / "CLASSIC Settings.yaml", CANONICAL_CURRENT_NESTED);
        const auto initial = settings::user_settings_open_gui_settings(temp.path().string());

        settings::UserSettingsUpdateDto update{};
        update.has_update_check = true;
        update.update_check = false;
        update.has_update_source = true;
        update.update_source = "Both";
        update.has_auto_switch_after_scan = true;
        update.auto_switch_after_scan = false;
        update.has_game_version_selection = true;
        update.game_version_selection = "NextGen";
        update.has_game_root = true;
        update.has_game_root_value = true;
        update.game_root = "D:/Games/Fallout4";
        update.has_game_executable = true;
        update.has_game_executable_value = true;
        update.game_executable = "D:/Games/Fallout4/Fallout4.exe";
        update.has_documents_root = true;
        update.has_documents_root_value = true;
        update.documents_root = "D:/Documents/Fallout4";
        update.has_ini_folder = true;
        update.has_ini_folder_value = true;
        update.ini_folder = "D:/INI";
        update.has_mods_folder = true;
        update.has_mods_folder_value = true;
        update.mods_folder = "D:/Mods";
        update.has_fcx_mode = true;
        update.fcx_mode = true;
        update.has_simplify_logs = true;
        update.simplify_logs = true;
        update.has_show_statistics = true;
        update.show_statistics = true;
        update.has_formid_value_lookup = true;
        update.formid_value_lookup = true;
        update.has_formid_database_save = true;
        update.formid_database_save_game = "Fallout4";
        update.formid_database_save_paths.push_back("D:/Data/forms.db");
        update.has_move_unsolved_logs = true;
        update.move_unsolved_logs = false;
        update.has_unsolved_logs_destination = true;
        update.has_unsolved_logs_destination_value = true;
        update.unsolved_logs_destination = "D:/Unsolved";
        update.has_custom_scan_input = true;
        update.has_custom_scan_input_value = true;
        update.custom_scan_input = "D:/CrashLogs";
        update.has_max_concurrent_scans = true;
        update.max_concurrent_scans = 4;

        const auto committed = settings::user_settings_commit_update(
            temp.path().string(), initial.revision, update);
        REQUIRE(std::string(committed.status) == "committed");
        REQUIRE(committed.diagnostics.empty());

        const auto reopened = settings::user_settings_open_gui_settings(temp.path().string());
        REQUIRE(std::string(reopened.revision).rfind("sha256:", 0) == 0);
        REQUIRE(std::string(reopened.revision) != std::string(initial.revision));
        REQUIRE_FALSE(reopened.update_preferences.update_check_enabled);
        REQUIRE(std::string(reopened.update_preferences.update_source) == "Both");
        REQUIRE_FALSE(reopened.frontend_state.auto_switch_after_scan);
        REQUIRE(std::string(reopened.crash_log_scan.game_version_selection) == "NextGen");
        REQUIRE(reopened.crash_log_scan.fcx_mode);
        REQUIRE(reopened.crash_log_scan.simplify_logs);
        REQUIRE(reopened.crash_log_scan.show_statistics);
        REQUIRE(reopened.crash_log_scan.formid_value_lookup);
        REQUIRE_FALSE(reopened.crash_log_scan.move_unsolved_logs);
        REQUIRE(std::string(reopened.crash_log_scan.unsolved_logs_destination) == "D:/Unsolved");
        REQUIRE(std::string(reopened.crash_log_scan.custom_scan_input) == "D:/CrashLogs");
        REQUIRE(reopened.crash_log_scan.max_concurrent_scans == 4u);
        REQUIRE(std::string(reopened.game_setup.game_root) == "D:/Games/Fallout4");
        REQUIRE(std::string(reopened.game_setup.mods_root) == "D:/Mods");
        REQUIRE(reopened.game_setup.has_resolved_papyrus_log);
        REQUIRE(fs::path(std::string(reopened.game_setup.resolved_papyrus_log)) ==
                fs::path("D:/Documents/Fallout4") / "Logs" / "Script" / "Papyrus.0.log");
        REQUIRE(formid_rows_for_game(reopened.crash_log_scan.scan_formid_database_paths, "Fallout4") ==
                std::vector<std::string>{"D:/Data/forms.db"});
        REQUIRE(formid_rows_for_game(reopened.crash_log_scan.scan_formid_database_paths, "Fallout4VR") ==
                std::vector<std::string>{"D:/Data/forms.db"});
        const auto persisted = read_bytes(temp.path() / "CLASSIC Settings.yaml");
        REQUIRE(persisted.find("INI Folder Path:") != std::string::npos);
        REQUIRE(persisted.find("D:/INI") != std::string::npos);
    }

    SECTION("resolved_papyrus_log falls back to documents_root when explicit papyrus_log is absent") {
        TemporaryDirectory temp("classic-bridge-settings-papyrus-fallback");
        write_bytes(temp.path() / "CLASSIC Settings.yaml",
                    "schema_version: \"1.0\"\n"
                    "CLASSIC_Settings:\n"
                    "  Documents Folder Path: 'D:/Documents/My Games/Fallout4'\n");

        const auto snapshot = settings::user_settings_open_gui_settings(temp.path().string());
        REQUIRE(snapshot.game_setup.has_resolved_papyrus_log);
        REQUIRE(fs::path(std::string(snapshot.game_setup.resolved_papyrus_log)) ==
                fs::path("D:/Documents/My Games/Fallout4") / "Logs" / "Script" / "Papyrus.0.log");
    }

    SECTION("commit_update preserves unknown entries and rejects invalid updates atomically") {
        TemporaryDirectory temp("classic-bridge-settings-commit-preserve");
        const auto file = temp.path() / "CLASSIC Settings.yaml";
        write_bytes(file, UNKNOWN_ENTRIES);
        const auto initial = settings::user_settings_open_gui_settings(temp.path().string());

        settings::UserSettingsUpdateDto valid{};
        valid.has_update_check = true;
        valid.update_check = false;
        const auto commit =
            settings::user_settings_commit_update(temp.path().string(), initial.revision, valid);
        REQUIRE(std::string(commit.status) == "committed");
        const auto written = read_bytes(file);
        REQUIRE(written.find("ThirdPartyPlugin") != std::string::npos);
        REQUIRE(written.find("Future Scan Knob") != std::string::npos);
        REQUIRE(written.find("future_flag") != std::string::npos);

        const auto after_valid = settings::user_settings_open_gui_settings(temp.path().string());
        settings::UserSettingsUpdateDto invalid{};
        invalid.has_update_check = true;
        invalid.update_check = true;
        invalid.has_max_concurrent_scans = true;
        invalid.max_concurrent_scans = -9;
        const auto rejected =
            settings::user_settings_commit_update(temp.path().string(), after_valid.revision, invalid);
        REQUIRE(std::string(rejected.status) == "rejected");
        REQUIRE_FALSE(rejected.diagnostics.empty());
        REQUIRE_FALSE(std::string(rejected.diagnostics[0].field_path).empty());
        REQUIRE_FALSE(std::string(rejected.diagnostics[0].code).empty());
        REQUIRE_FALSE(std::string(rejected.diagnostics[0].message).empty());
        REQUIRE(read_bytes(file) == written);
    }

    SECTION("commit_update reports conflict on external edit, deletion, corruption, and rejects invalid tokens") {
        TemporaryDirectory temp("classic-bridge-settings-stale-revision");
        const auto file = temp.path() / "CLASSIC Settings.yaml";
        write_bytes(file, CANONICAL_CURRENT_NESTED);
        const auto initial = settings::user_settings_open_gui_settings(temp.path().string());

        settings::UserSettingsUpdateDto update{};
        update.has_update_check = true;
        update.update_check = false;

        bool caught_bad_revision = false;
        try {
            (void)settings::user_settings_commit_update(temp.path().string(), "bogus-token", update);
        } catch (const rust::Error& error) {
            const std::string message(error.what());
            caught_bad_revision = message.rfind("invalid_user_settings_revision: ", 0) == 0;
        }
        REQUIRE(caught_bad_revision);

        const std::string external =
            "schema_version: \"1.0\"\n"
            "CLASSIC_Settings:\n"
            "  Managed Game: Fallout 4\n"
            "  Update Check: false\n"
            "ExternalEditor:\n"
            "  changed_after_open: true\n";
        write_bytes(file, external);

        const auto edit_conflict =
            settings::user_settings_commit_update(temp.path().string(), initial.revision, update);
        REQUIRE(std::string(edit_conflict.status) == "conflict");
        REQUIRE(std::string(edit_conflict.expected_revision) == std::string(initial.revision));
        REQUIRE(std::string(edit_conflict.actual_revision) != std::string(initial.revision));
        REQUIRE(read_bytes(file) == external);

        write_bytes(file, "schema_version: [corrupt\n");
        const auto corrupt_conflict =
            settings::user_settings_commit_update(temp.path().string(), initial.revision, update);
        REQUIRE(std::string(corrupt_conflict.status) == "conflict");
        REQUIRE(std::string(corrupt_conflict.expected_revision) == std::string(initial.revision));

        fs::remove(file);
        const auto deleted_conflict =
            settings::user_settings_commit_update(temp.path().string(), initial.revision, update);
        REQUIRE(std::string(deleted_conflict.status) == "conflict");
        REQUIRE(std::string(deleted_conflict.expected_revision) == std::string(initial.revision));
        REQUIRE(std::string(deleted_conflict.actual_revision) == "missing");
        REQUIRE_FALSE(fs::exists(file));
    }

    SECTION("commit_update rejects matching malformed, newer-major, and flat documents untouched") {
        settings::UserSettingsUpdateDto update{};
        update.has_update_check = true;
        update.update_check = true;

        for (const std::string_view raw : {
                 std::string_view("schema_version: \"1.0\"\nCLASSIC_Settings: [\n"),
                 std::string_view("schema_version: \"99.0\"\nCLASSIC_Settings:\n  Update Check: true\n"),
                 std::string_view("fcx_mode: true\nupdate_check: false\n"),
             }) {
            TemporaryDirectory temp("classic-bridge-settings-reject-untrusted");
            const auto file = temp.path() / "CLASSIC Settings.yaml";
            write_bytes(file, raw);
            const auto opened = settings::user_settings_open_gui_settings(temp.path().string());

            const auto rejected =
                settings::user_settings_commit_update(temp.path().string(), opened.revision, update);
            REQUIRE(std::string(rejected.status) == "rejected");
            REQUIRE_FALSE(rejected.diagnostics.empty());
            REQUIRE(read_bytes(file) == raw);
            REQUIRE_FALSE(fs::exists(temp.path() / "CLASSIC Settings.yaml.commit.lock"));
        }
    }

    SECTION("game-aware FormID database saves remove legacy VR key with diagnostic and preserve other games") {
        TemporaryDirectory temp("classic-bridge-settings-formid-save");
        const auto file = temp.path() / "CLASSIC Settings.yaml";
        write_bytes(file, VR_SHARED_AND_LEGACY);
        const auto initial = settings::user_settings_open_gui_settings(temp.path().string());

        // Saving Skyrim rows preserves Fallout4 and Fallout4VR rows untouched.
        settings::UserSettingsUpdateDto skyrim_save{};
        skyrim_save.has_formid_database_save = true;
        skyrim_save.formid_database_save_game = "Skyrim";
        skyrim_save.formid_database_save_paths.push_back("databases/Skyrim FormIDs.db");
        skyrim_save.formid_database_save_paths.push_back("D:/Added/Skyrim Extra.db");
        const auto skyrim_commit = settings::user_settings_commit_update(
            temp.path().string(), initial.revision, skyrim_save);
        REQUIRE(std::string(skyrim_commit.status) == "committed");
        REQUIRE(skyrim_commit.diagnostics.empty());
        REQUIRE(read_bytes(file).find("Fallout4VR:") != std::string::npos);

        // Saving Fallout4VR rows writes to shared Fallout4 key and removes legacy Fallout4VR key.
        const auto after_skyrim = settings::user_settings_open_gui_settings(temp.path().string());
        settings::UserSettingsUpdateDto vr_save{};
        vr_save.has_formid_database_save = true;
        vr_save.formid_database_save_game = "Fallout4VR";
        vr_save.formid_database_save_paths.push_back("databases/Fallout4 FormIDs.db");
        vr_save.formid_database_save_paths.push_back("D:/Added/VR Extra.db");
        const auto vr_commit =
            settings::user_settings_commit_update(temp.path().string(), after_skyrim.revision, vr_save);
        REQUIRE(std::string(vr_commit.status) == "committed");
        REQUIRE(vr_commit.diagnostics.size() == 1u);
        REQUIRE(std::string(vr_commit.diagnostics[0].code) == "legacy_formid_databases_key_removed");
        const auto after_vr = read_bytes(file);
        REQUIRE(after_vr.find("Fallout4VR:") == std::string::npos);
        REQUIRE(after_vr.find("D:/Added/VR Extra.db") != std::string::npos);
        REQUIRE(after_vr.find("D:/Added/Skyrim Extra.db") != std::string::npos);
    }

    SECTION("commit_update with missing base bootstraps, conflicts on existing documents, and preserves aliases") {
        TemporaryDirectory temp("classic-bridge-settings-bootstrap");

        // Invalid bootstrap update is rejected without creating any file.
        settings::UserSettingsUpdateDto invalid{};
        invalid.has_max_concurrent_scans = true;
        invalid.max_concurrent_scans = -9;
        const auto rejected = settings::user_settings_commit_update(temp.path().string(), "missing", invalid);
        REQUIRE(std::string(rejected.status) == "rejected");
        REQUIRE_FALSE(rejected.diagnostics.empty());
        REQUIRE(snapshot_files(temp.path()).empty());

        // Commit bootstrap with overrides writes a current document.
        settings::UserSettingsUpdateDto overrides{};
        overrides.has_update_check = true;
        overrides.update_check = false;
        overrides.has_max_concurrent_scans = true;
        overrides.max_concurrent_scans = 4;
        const auto committed = settings::user_settings_commit_update(temp.path().string(), "missing", overrides);
        REQUIRE(std::string(committed.status) == "committed");
        const auto opened = settings::user_settings_open_gui_settings(temp.path().string());
        REQUIRE(std::string(opened.classification) == "current");
        REQUIRE_FALSE(opened.update_preferences.update_check_enabled);
        REQUIRE(opened.crash_log_scan.max_concurrent_scans == 4u);

        // Passing "missing" against an existing canonical, malformed, or newer-major document returns conflict.
        const auto existing_conflict =
            settings::user_settings_commit_update(temp.path().string(), "missing", overrides);
        REQUIRE(std::string(existing_conflict.status) == "conflict");
        REQUIRE(std::string(existing_conflict.expected_revision) == "missing");
        REQUIRE(std::string(existing_conflict.actual_revision) == std::string(opened.revision));

        write_bytes(temp.path() / "CLASSIC Settings.yaml", "schema_version: \"1.0\"\nCLASSIC_Settings: [\n");
        REQUIRE(std::string(settings::user_settings_commit_update(temp.path().string(), "missing", overrides).status) ==
                "conflict");
        write_bytes(temp.path() / "CLASSIC Settings.yaml",
                    "schema_version: \"99.0\"\nCLASSIC_Settings:\n  Update Check: true\n");
        REQUIRE(std::string(settings::user_settings_commit_update(temp.path().string(), "missing", overrides).status) ==
                "conflict");

        // Committing an unrelated canonical field preserves alias-only, canonical-alias conflict, and invalid known values.
        TemporaryDirectory compat_temp("classic-bridge-settings-commit-compat");
        const auto compat_file = compat_temp.path() / "CLASSIC Settings.yaml";
        settings::UserSettingsUpdateDto touch_update_check{};
        touch_update_check.has_update_check = true;
        touch_update_check.update_check = true;

        write_bytes(compat_file,
                    "schema_version: \"1.0\"\n"
                    "CLASSIC_Settings:\n"
                    "  Custom Scan Folder: E:/Alias Crash Logs\n");
        auto rev = settings::user_settings_open_gui_settings(compat_temp.path().string()).revision;
        REQUIRE(std::string(
                    settings::user_settings_commit_update(compat_temp.path().string(), rev, touch_update_check).status) ==
                "committed");
        const auto after_alias_commit = read_bytes(compat_file);
        REQUIRE(after_alias_commit.find("Custom Scan Folder") != std::string::npos);
        REQUIRE(after_alias_commit.find("E:/Alias Crash Logs") != std::string::npos);

        write_bytes(compat_file,
                    "schema_version: \"1.0\"\n"
                    "CLASSIC_Settings:\n"
                    "  MODS Folder Path: D:/Canonical Mods\n"
                    "  Staging Mods Folder: E:/Alias Mods\n"
                    "  SCAN Custom Path: D:/Canonical Crash Logs\n"
                    "  Custom Scan Folder: E:/Alias Crash Logs\n");
        rev = settings::user_settings_open_gui_settings(compat_temp.path().string()).revision;
        REQUIRE(std::string(
                    settings::user_settings_commit_update(compat_temp.path().string(), rev, touch_update_check).status) ==
                "committed");
        const auto after_conflict_commit = read_bytes(compat_file);
        REQUIRE(after_conflict_commit.find("Staging Mods Folder") != std::string::npos);
        REQUIRE(after_conflict_commit.find("E:/Alias Mods") != std::string::npos);
        REQUIRE(after_conflict_commit.find("Custom Scan Folder") != std::string::npos);
        REQUIRE(after_conflict_commit.find("E:/Alias Crash Logs") != std::string::npos);

        write_bytes(compat_file,
                    "schema_version: \"1.0\"\n"
                    "CLASSIC_Settings:\n"
                    "  Update Check: sometimes\n"
                    "  Game Version: Future\n"
                    "  Max Concurrent Scans: -4\n");
        rev = settings::user_settings_open_gui_settings(compat_temp.path().string()).revision;
        REQUIRE(std::string(
                    settings::user_settings_commit_update(compat_temp.path().string(), rev, touch_update_check).status) ==
                "committed");
        const auto after_invalid_commit = read_bytes(compat_file);
        REQUIRE(after_invalid_commit.find("Game Version") != std::string::npos);
        REQUIRE(after_invalid_commit.find("Future") != std::string::npos);
        REQUIRE(after_invalid_commit.find("Max Concurrent Scans") != std::string::npos);
        REQUIRE(after_invalid_commit.find("-4") != std::string::npos);
    }
}

// ── user-settings.geometry ──────────────────────────────────────────────────

TEST_CASE("CXX user_settings_commit_frontend_geometry_transition commits and reports lock failures",
          "[bridge][user-settings][geometry]") {
    SECTION("commits main_tab geometry and updates revision") {
        TemporaryDirectory temp("classic-bridge-settings-geom-commit");
        write_bytes(temp.path() / "CLASSIC Settings.yaml", CANONICAL_CURRENT_NESTED);
        const auto initial = settings::user_settings_open_gui_settings(temp.path().string());

        settings::UserSettingsWindowGeometryUpdateDto update{};
        update.tab = "main_tab";
        update.width = 900;
        update.height = 650;
        update.maximized = false;

        const auto outcome = settings::user_settings_commit_frontend_geometry_transition(
            temp.path().string(), initial.revision, update);

        REQUIRE(std::string(outcome.status) == "committed");
        REQUIRE(outcome.diagnostics.empty());

        const auto current = settings::user_settings_open_gui_settings(temp.path().string());
        const auto& main_tab = window_geometry_for_tab(current, "main_tab");
        REQUIRE_FALSE(main_tab.maximized);
        REQUIRE(main_tab.width == 900u);
        REQUIRE(main_tab.height == 650u);
        REQUIRE(std::string(current.revision).rfind("sha256:", 0) == 0);
        REQUIRE(std::string(current.revision) != std::string(initial.revision));
    }

    SECTION("lock directory blocker raises rust::Error with commit_lock_open_failed prefix") {
        TemporaryDirectory temp("classic-bridge-settings-geom-lock");
        write_bytes(temp.path() / "CLASSIC Settings.yaml", CANONICAL_CURRENT_NESTED);
        const auto initial = settings::user_settings_open_gui_settings(temp.path().string());
        fs::create_directory(temp.path() / "CLASSIC Settings.yaml.commit.lock");

        settings::UserSettingsWindowGeometryUpdateDto update{};
        update.tab = "main_tab";
        update.width = 900;
        update.height = 650;
        update.maximized = false;

        bool caught_lock_error = false;
        try {
            (void)settings::user_settings_commit_frontend_geometry_transition(
                temp.path().string(), initial.revision, update);
        } catch (const rust::Error& error) {
            const std::string message(error.what());
            const auto split = message.find(": ");
            caught_lock_error = split != std::string::npos &&
                                message.substr(0, split) == "commit_lock_open_failed" &&
                                message.size() > split + 2;
        }

        REQUIRE(caught_lock_error);
        const auto current = settings::user_settings_open_gui_settings(temp.path().string());
        const auto& main_tab = window_geometry_for_tab(current, "main_tab");
        REQUIRE(main_tab.width == 640u);
        REQUIRE(main_tab.height == 500u);
    }

    SECTION("rejects unknown tab token, out-of-range dimensions, and missing documents without writing") {
        TemporaryDirectory temp("classic-bridge-settings-geom-reject");
        const auto file = temp.path() / "CLASSIC Settings.yaml";
        write_bytes(file, CANONICAL_CURRENT_NESTED);
        const auto initial = settings::user_settings_open_gui_settings(temp.path().string());

        settings::UserSettingsWindowGeometryUpdateDto bad_tab{};
        bad_tab.tab = "settings_dialog";
        bad_tab.width = 800;
        bad_tab.height = 600;
        const auto tab_rejected = settings::user_settings_commit_frontend_geometry_transition(
            temp.path().string(), initial.revision, bad_tab);
        REQUIRE(std::string(tab_rejected.status) == "rejected");
        REQUIRE(tab_rejected.diagnostics.size() == 1u);
        REQUIRE(std::string(tab_rejected.diagnostics[0].code) == "invalid_enum_gui_window");

        settings::UserSettingsWindowGeometryUpdateDto bad_dims{};
        bad_dims.tab = "main_tab";
        bad_dims.width = 0;
        bad_dims.height = -1;
        const auto dims_rejected = settings::user_settings_commit_frontend_geometry_transition(
            temp.path().string(), initial.revision, bad_dims);
        REQUIRE(std::string(dims_rejected.status) == "rejected");
        REQUIRE(dims_rejected.diagnostics.size() == 2u);
        REQUIRE(read_bytes(file) == CANONICAL_CURRENT_NESTED);

        TemporaryDirectory missing("classic-bridge-settings-geom-missing");
        settings::UserSettingsWindowGeometryUpdateDto valid{};
        valid.tab = "main_tab";
        valid.width = 900;
        valid.height = 650;
        const auto missing_rejected =
            settings::user_settings_commit_frontend_geometry_transition(missing.path().string(), "missing", valid);
        REQUIRE(std::string(missing_rejected.status) == "rejected");
        REQUIRE(snapshot_files(missing.path()).empty());
    }
}

// ── user-settings.commit_current ────────────────────────────────────────────

TEST_CASE("CXX user_settings_commit_current handles one-shot bootstrap, patch, rejection, and lock failures",
          "[bridge][user-settings][commit-current]") {
    SECTION("bootstraps missing document and patches current document while preserving unknown entries") {
        TemporaryDirectory missing("classic-bridge-settings-commit-current-missing");
        settings::UserSettingsUpdateDto set_dest{};
        set_dest.has_unsolved_logs_destination = true;
        set_dest.has_unsolved_logs_destination_value = true;
        set_dest.unsolved_logs_destination = "D:/CLASSIC/OneShot";

        const auto bootstrapped = settings::user_settings_commit_current(missing.path().string(), set_dest);
        REQUIRE(std::string(bootstrapped.status) == "committed");
        REQUIRE(bootstrapped.diagnostics.empty());

        const auto opened_bootstrap = settings::user_settings_open_gui_settings(missing.path().string());
        REQUIRE(std::string(opened_bootstrap.classification) == "current");
        REQUIRE(std::string(opened_bootstrap.revision).rfind("sha256:", 0) == 0);
        REQUIRE(opened_bootstrap.crash_log_scan.has_unsolved_logs_destination);
        REQUIRE(std::string(opened_bootstrap.crash_log_scan.unsolved_logs_destination) == "D:/CLASSIC/OneShot");

        TemporaryDirectory existing("classic-bridge-settings-commit-current-existing");
        const auto file = existing.path() / "CLASSIC Settings.yaml";
        write_bytes(file, UNKNOWN_ENTRIES);

        const auto patched = settings::user_settings_commit_current(existing.path().string(), set_dest);
        REQUIRE(std::string(patched.status) == "committed");
        const auto after_patch = read_bytes(file);
        REQUIRE(after_patch.find("ThirdPartyPlugin") != std::string::npos);
        REQUIRE(after_patch.find("Future Scan Knob") != std::string::npos);
        REQUIRE(after_patch.find("future_flag") != std::string::npos);

        settings::UserSettingsUpdateDto reset_dest{};
        reset_dest.has_unsolved_logs_destination = true;
        reset_dest.has_unsolved_logs_destination_value = false;
        const auto cleared = settings::user_settings_commit_current(existing.path().string(), reset_dest);
        REQUIRE(std::string(cleared.status) == "committed");
        const auto opened_cleared = settings::user_settings_open_gui_settings(existing.path().string());
        REQUIRE_FALSE(opened_cleared.crash_log_scan.has_unsolved_logs_destination);
    }

    SECTION("rejects invalid fields and non-eligible bases without writing or creating lock files") {
        TemporaryDirectory invalid_dir("classic-bridge-settings-commit-current-invalid");
        settings::UserSettingsUpdateDto invalid_dest{};
        invalid_dest.has_unsolved_logs_destination = true;
        invalid_dest.has_unsolved_logs_destination_value = true;
        invalid_dest.unsolved_logs_destination = "relative/unsolved";

        const auto rejected = settings::user_settings_commit_current(invalid_dir.path().string(), invalid_dest);
        REQUIRE(std::string(rejected.status) == "rejected");
        REQUIRE_FALSE(rejected.diagnostics.empty());
        REQUIRE(snapshot_files(invalid_dir.path()).empty());

        settings::UserSettingsUpdateDto valid_dest{};
        valid_dest.has_unsolved_logs_destination = true;
        valid_dest.has_unsolved_logs_destination_value = true;
        valid_dest.unsolved_logs_destination = "D:/CLASSIC/Unsolved";

        for (const std::string_view raw : {
                 std::string_view("schema_version: \"1.0\"\nCLASSIC_Settings: [\n"),
                 std::string_view("schema_version: \"99.0\"\nCLASSIC_Settings:\n  Update Check: true\n"),
                 std::string_view("fcx_mode: true\nupdate_check: false\n"),
             }) {
            TemporaryDirectory base_dir("classic-bridge-settings-commit-current-base");
            const auto file = base_dir.path() / "CLASSIC Settings.yaml";
            write_bytes(file, raw);

            const auto outcome = settings::user_settings_commit_current(base_dir.path().string(), valid_dest);
            REQUIRE(std::string(outcome.status) == "rejected");
            REQUIRE_FALSE(outcome.diagnostics.empty());
            REQUIRE(read_bytes(file) == raw);
            REQUIRE_FALSE(fs::exists(base_dir.path() / "CLASSIC Settings.yaml.commit.lock"));
        }
    }

    SECTION("lock directory blocker raises rust::Error with commit_lock_open_failed prefix") {
        TemporaryDirectory temp("classic-bridge-settings-commit-current-lock");
        write_bytes(temp.path() / "CLASSIC Settings.yaml", CANONICAL_CURRENT_NESTED);
        fs::create_directory(temp.path() / "CLASSIC Settings.yaml.commit.lock");

        settings::UserSettingsUpdateDto update{};
        update.has_unsolved_logs_destination = true;
        update.has_unsolved_logs_destination_value = true;
        update.unsolved_logs_destination = "D:/CLASSIC/Unsolved";

        bool caught_lock_error = false;
        try {
            (void)settings::user_settings_commit_current(temp.path().string(), update);
        } catch (const rust::Error& error) {
            const std::string message(error.what());
            const auto split = message.find(": ");
            caught_lock_error = split != std::string::npos &&
                                message.substr(0, split) == "commit_lock_open_failed" &&
                                message.size() > split + 2;
        }
        REQUIRE(caught_lock_error);
    }
}

// ── user-settings.startup ───────────────────────────────────────────────────

TEST_CASE("CXX user_settings_prepare_interactive_startup runs migration before bootstrap in one pass",
          "[bridge][user-settings][startup]") {
    SECTION("fresh installation root silently bootstraps canonical settings once") {
        TemporaryDirectory temp("classic-bridge-settings-startup-fresh");
        const auto settings_path = temp.path() / "CLASSIC Settings.yaml";

        const auto first = settings::user_settings_prepare_interactive_startup(temp.path().string());

        REQUIRE(std::string(first.migration_status) == "not_required");
        REQUIRE(first.migration_diagnostics.empty());
        REQUIRE(std::string(first.bootstrap_status) == "bootstrapped");
        REQUIRE(first.bootstrap_diagnostics.empty());
        REQUIRE(first.log_entries.size() == 1u);
        REQUIRE(std::string(first.log_entries[0].level) == "info");
        REQUIRE(std::string(first.log_entries[0].message) ==
                "Silent Startup Bootstrap created canonical CLASSIC Settings.yaml");
        REQUIRE(fs::exists(settings_path));
        REQUIRE_FALSE(fs::exists(temp.path() / "CLASSIC Backup"));
        REQUIRE(std::string(first.snapshot.classification) == "current");
        REQUIRE(std::string(first.snapshot.commit_eligibility) == "eligible");
        REQUIRE(std::string(first.snapshot.revision).rfind("sha256:", 0) == 0);
        REQUIRE(first.snapshot.diagnostics.empty());

        const auto second = settings::user_settings_prepare_interactive_startup(temp.path().string());
        REQUIRE(std::string(second.migration_status) == "not_required");
        REQUIRE(std::string(second.bootstrap_status) == "not_required");
        REQUIRE(second.bootstrap_diagnostics.empty());
        REQUIRE(second.log_entries.empty());
        REQUIRE(std::string(second.snapshot.revision) == std::string(first.snapshot.revision));
    }

    SECTION("legacy-location settings migrate before bootstrap and return canonical snapshot") {
        TemporaryDirectory temp("classic-bridge-settings-startup-legacy");
        const auto legacy_dir = temp.path() / "CLASSIC Data";
        fs::create_directories(legacy_dir);
        const auto legacy_path = legacy_dir / "CLASSIC Settings.yaml";
        write_bytes(legacy_path, CANONICAL_CURRENT_NESTED);

        const auto outcome = settings::user_settings_prepare_interactive_startup(temp.path().string());

        REQUIRE(std::string(outcome.migration_status) == "applied");
        REQUIRE(outcome.migration_diagnostics.empty());
        REQUIRE(outcome.log_entries.size() == 1u);
        REQUIRE(std::string(outcome.log_entries[0].level) == "info");
        REQUIRE(std::string(outcome.log_entries[0].message) ==
                "Silent Startup Migration migrated User Settings to canonical layout");
        const auto backups = migration_backup_files(temp.path());
        REQUIRE(backups.size() == 1u);
        REQUIRE(read_bytes(backups[0]) == CANONICAL_CURRENT_NESTED);
        REQUIRE(std::string(outcome.bootstrap_status) == "not_required");
        REQUIRE(outcome.bootstrap_diagnostics.empty());
        REQUIRE(fs::exists(temp.path() / "CLASSIC Settings.yaml"));
        REQUIRE(std::string(outcome.snapshot.classification) == "current");
        REQUIRE(std::string(outcome.snapshot.commit_eligibility) == "eligible");
    }

    SECTION("malformed settings remain untouched and return blocked_untrusted diagnostics") {
        TemporaryDirectory temp("classic-bridge-settings-startup-malformed");
        const auto settings_path = temp.path() / "CLASSIC Settings.yaml";
        const std::string broken = "schema_version: [malformed\n";
        write_bytes(settings_path, broken);

        const auto outcome = settings::user_settings_prepare_interactive_startup(temp.path().string());

        REQUIRE(std::string(outcome.migration_status) == "not_required");
        REQUIRE(std::string(outcome.bootstrap_status) == "not_required");
        REQUIRE(outcome.log_entries.empty());
        REQUIRE(std::string(outcome.snapshot.classification) == "malformed");
        REQUIRE(std::string(outcome.snapshot.commit_eligibility) == "blocked_untrusted");
        REQUIRE_FALSE(outcome.snapshot.diagnostics.empty());
        REQUIRE(read_bytes(settings_path) == broken);
    }

    SECTION("unwritable missing root reports failed bootstrap and returns published defaults") {
        TemporaryDirectory temp("classic-bridge-settings-startup-unwritable");
        const auto nonexistent = temp.path() / "missing-root";

        const auto outcome = settings::user_settings_prepare_interactive_startup(nonexistent.string());

        REQUIRE(std::string(outcome.migration_status) == "not_required");
        REQUIRE(std::string(outcome.bootstrap_status) == "failed");
        REQUIRE(outcome.bootstrap_diagnostics.size() == 1u);
        REQUIRE_FALSE(std::string(outcome.bootstrap_diagnostics[0].code).empty());
        REQUIRE_FALSE(std::string(outcome.bootstrap_diagnostics[0].message).empty());
        REQUIRE(outcome.log_entries.size() == 1u);
        REQUIRE(std::string(outcome.log_entries[0].level) == "warning");
        REQUIRE(std::string(outcome.log_entries[0].message).rfind("User Settings bootstrap failed [", 0) == 0);
        REQUIRE_FALSE(fs::exists(nonexistent));
        REQUIRE(std::string(outcome.snapshot.classification) == "missing");
        REQUIRE(std::string(outcome.snapshot.revision) == "missing");
    }
}

// ── user-settings.validation ────────────────────────────────────────────────

TEST_CASE("CXX user_settings_validation_metadata and user_settings_is_absolute_path expose core rules",
          "[bridge][user-settings][validation]") {
    const auto metadata = settings::user_settings_validation_metadata();
    REQUIRE(metadata.max_concurrent_scans_max == 32u);

    std::vector<std::pair<std::string, std::string>> game_versions;
    for (const auto& option : metadata.game_version_options) {
        game_versions.emplace_back(std::string(option.token), std::string(option.label));
    }
    REQUIRE(game_versions == std::vector<std::pair<std::string, std::string>>{
                                 {"auto", "Auto"},
                                 {"Original", "Original"},
                                 {"NextGen", "NextGen"},
                                 {"AnniversaryEdition", "AnniversaryEdition"},
                                 {"VR", "VR"},
                             });

    std::vector<std::pair<std::string, std::string>> update_sources;
    for (const auto& option : metadata.update_source_options) {
        update_sources.emplace_back(std::string(option.token), std::string(option.label));
    }
    REQUIRE(update_sources == std::vector<std::pair<std::string, std::string>>{
                                  {"GitHub", "GitHub"},
                                  {"Both", "Both"},
                              });

    REQUIRE(settings::user_settings_is_absolute_path("C:\\CLASSIC\\Unsolved"));
    REQUIRE(settings::user_settings_is_absolute_path("D:/CLASSIC/Unsolved"));
    REQUIRE(settings::user_settings_is_absolute_path("\\\\server\\share\\Unsolved"));
    REQUIRE(settings::user_settings_is_absolute_path(
        "/home/deck/.local/share/Steam/steamapps/compatdata/377160/pfx/drive_c/Unsolved"));

    REQUIRE_FALSE(settings::user_settings_is_absolute_path(""));
    REQUIRE_FALSE(settings::user_settings_is_absolute_path("   "));
    REQUIRE_FALSE(settings::user_settings_is_absolute_path("relative/unsolved"));
    REQUIRE_FALSE(settings::user_settings_is_absolute_path("C:relative/unsolved"));
    REQUIRE_FALSE(settings::user_settings_is_absolute_path("\\rooted\\without\\drive"));
}
