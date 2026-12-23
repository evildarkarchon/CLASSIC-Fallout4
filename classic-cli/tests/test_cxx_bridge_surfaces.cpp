// SPDX-License-Identifier: MIT
//
// Standalone Catch2 bridge tests for CXX-enrolled bridge surfaces that are
// exercised across the Rust/C++ boundary:
//   - file-backups (`classic::files::create_game_backup`,
//                   `classic::files::restore_game_backup`,
//                   `classic::files::remove_game_backup`,
//                   `classic::files::prepare_open_backups_dir`)
//   - game-identity (`classic::shared::game_id_as_str`)
//   - game-setup (`classic::scangame::plan_first_run_game_setup_intake`,
//                 `classic::scangame::run_game_setup_scan_and_write_report`,
//                 `classic::scangame::validate_game_setup_paths`,
//                 `classic::scangame::normalize_accepted_game_setup_paths`)
//   - report-catalog (`classic::files::report_catalog_*`)
//   - custom-scan-validation (`classic::scanner::validate_custom_scan_folder`)

#include <catch2/catch_test_macros.hpp>

#include "bridge_test_helpers.hpp"
#include "rust/cxx.h"
#include "classic_cxx_bridge/files.h"
#include "classic_cxx_bridge/scangame.h"
#include "classic_cxx_bridge/scanner.h"
#include "classic_cxx_bridge/shared.h"

#include <chrono>
#include <filesystem>
#include <map>
#include <string>
#include <string_view>
#include <vector>

namespace {

namespace fs = std::filesystem;
using classic::bridge_test::TemporaryDirectory;
using classic::bridge_test::read_bytes;
using classic::bridge_test::snapshot_files;
using classic::bridge_test::write_bytes;

} // namespace

// ── file-backups ────────────────────────────────────────────────────────────

TEST_CASE("CXX stateless game-target backups create, restore, remove, and prepare backups folder",
          "[bridge][file-backups]") {
    SECTION("stateless backup lifecycle creates copy and restores mutated source") {
        TemporaryDirectory temp("classic-bridge-backups-managed");
        const auto source = temp.path() / "f4se_fixture.dll";
        write_bytes(source, "original bytes\n");
        write_bytes(temp.path() / "sentinel.txt", "keep\n");

        const auto backup_dir = temp.path() / "CLASSIC_Backups" / "XSE_Backup";
        REQUIRE_FALSE(fs::exists(backup_dir));

        const std::string created(classic::files::create_game_backup(temp.path().string(), "xse"));
        REQUIRE(created == "Script Extender (XSE) backup created (1 file).");
        REQUIRE(fs::is_directory(backup_dir));
        REQUIRE(read_bytes(backup_dir / "f4se_fixture.dll") == "original bytes\n");

        write_bytes(source, "changed\n");
        const std::string restored(classic::files::restore_game_backup(temp.path().string(), "xse"));
        REQUIRE(restored == "Script Extender (XSE) backup restored (1 file).");
        REQUIRE(read_bytes(source) == "original bytes\n");
        REQUIRE(snapshot_files(temp.path()) ==
                std::map<std::string, std::string>{
                    {"CLASSIC_Backups/XSE_Backup/f4se_fixture.dll", "original bytes\n"},
                    {"f4se_fixture.dll", "original bytes\n"},
                    {"sentinel.txt", "keep\n"}});
    }

    SECTION("removing backup deletes backup tree while retaining original files") {
        TemporaryDirectory temp("classic-bridge-backups-remove");
        const auto source = temp.path() / "f4se_fixture.dll";
        write_bytes(source, "original bytes\n");
        write_bytes(temp.path() / "sentinel.txt", "keep\n");

        (void)classic::files::create_game_backup(temp.path().string(), "xse");
        write_bytes(source, "changed\n");
        const std::string restored(classic::files::restore_game_backup(temp.path().string(), "xse"));
        REQUIRE(restored == "Script Extender (XSE) backup restored (1 file).");

        const std::string removed(classic::files::remove_game_backup(temp.path().string(), "xse"));
        REQUIRE(removed == "Script Extender (XSE) backup removed.");

        REQUIRE_FALSE(fs::exists(temp.path() / "CLASSIC_Backups" / "XSE_Backup"));
        REQUIRE(snapshot_files(temp.path()) ==
                std::map<std::string, std::string>{
                    {"f4se_fixture.dll", "original bytes\n"},
                    {"sentinel.txt", "keep\n"}});
    }

    SECTION("prepare_open_backups_dir resolves fallback and prepares game backups folder") {
        TemporaryDirectory temp("classic-bridge-backups-open-dir");
        const auto game_root = temp.path() / "Fallout4";
        const auto install_root = temp.path() / "CLASSIC";
        fs::create_directories(game_root);
        fs::create_directories(install_root);

        REQUIRE(std::string(classic::files::prepare_open_backups_dir("", install_root.string())).empty());

        const auto install_backup = install_root / "CLASSIC Backup";
        fs::create_directories(install_backup);
        REQUIRE(fs::path(std::string(classic::files::prepare_open_backups_dir("", install_root.string()))) ==
                install_backup);

        const auto expected = game_root / "CLASSIC_Backups";
        REQUIRE(fs::path(std::string(
                    classic::files::prepare_open_backups_dir(game_root.string(), install_root.string()))) ==
                expected);
        REQUIRE(fs::is_directory(expected));
    }
}

// ── game-identity ───────────────────────────────────────────────────────────

TEST_CASE("CXX game_id_as_str returns stable tokens for every GameId variant", "[bridge][game-identity]") {
    REQUIRE(std::string(classic::shared::game_id_as_str(classic::shared::GameId::Fallout4)) == "Fallout4");
    REQUIRE(std::string(classic::shared::game_id_as_str(classic::shared::GameId::Fallout4VR)) == "Fallout4VR");
    REQUIRE(std::string(classic::shared::game_id_as_str(classic::shared::GameId::Skyrim)) == "Skyrim");
    REQUIRE(std::string(classic::shared::game_id_as_str(classic::shared::GameId::Starfield)) == "Starfield");
}

// ── game-setup ──────────────────────────────────────────────────────────────

TEST_CASE("CXX plan_first_run_game_setup_intake enforces eligibility, proposals, validation, and read-only guard",
          "[bridge][game-setup-intake]") {
    auto seed_starfield_tree = [](const fs::path& root, bool include_game_root) {
        const std::string root_str = root.generic_string();
        std::string settings =
            "schema_version: '1.0'\n"
            "CLASSIC_Settings:\n"
            "  Managed Game: Starfield\n"
            "  Game Version: Original\n";
        if (include_game_root) {
            settings += "  Game Folder Path: '" + root_str + "/Game'\n";
        }
        settings +=
            "  Game EXE Path: '" + root_str + "/Game/Starfield.exe'\n"
            "  Documents Folder Path: '" + root_str + "/Docs'\n";
        write_bytes(root / "CLASSIC Settings.yaml", settings);
        write_bytes(root / "Game" / "Starfield.exe", "not a PE executable\n");
        write_bytes(root / "Docs" / "Starfield.ini", "[General]\n");
        write_bytes(root / "Docs" / "StarfieldPrefs.ini", "[General]\n");
        write_bytes(root / "Docs" / "StarfieldCustom.ini",
                    "[Archive]\nbInvalidateOlderFiles=1\nsResourceDataDirsFinal=\n");
    };

    SECTION("explicit saved setup paths do not prompt and leave files unchanged") {
        TemporaryDirectory temp("classic-bridge-intake-explicit");
        seed_starfield_tree(temp.path(), true);
        const auto before = snapshot_files(temp.path());

        const auto plan = classic::scangame::plan_first_run_game_setup_intake(temp.path().string());

        REQUIRE_FALSE(plan.should_prompt);
        REQUIRE(std::string(plan.base_revision).empty());
        REQUIRE(snapshot_files(temp.path()) == before);
    }

    SECTION("omitted game root plans a game_root proposal with XSE metadata and saved exe without writing") {
        TemporaryDirectory temp("classic-bridge-intake-proposal");
        seed_starfield_tree(temp.path(), false);
        write_bytes(temp.path() / "Game" / "sfse_loader.exe", "stub\n");
        const auto before = snapshot_files(temp.path());

        const auto plan = classic::scangame::plan_first_run_game_setup_intake(temp.path().string());

        REQUIRE(plan.should_prompt);
        REQUIRE_FALSE(std::string(plan.base_revision).empty());
        REQUIRE(std::string(plan.managed_game) == "Starfield");
        REQUIRE(std::string(plan.game_display_name) == "Starfield");
        REQUIRE(std::string(plan.selected_game_version) == "Original");
        REQUIRE(fs::path(std::string(plan.existing_game_executable)) == temp.path() / "Game" / "Starfield.exe");
        REQUIRE(std::string(plan.xse_name) == "SFSE");
        REQUIRE(std::string(plan.xse_loader_name) == "sfse_loader.exe");
        REQUIRE(plan.xse_loader_found);
        REQUIRE(plan.game_root_proposed);
        REQUIRE_FALSE(plan.docs_root_proposed);
        REQUIRE(fs::path(std::string(plan.game_root_input)) == temp.path() / "Game");
        REQUIRE(fs::path(std::string(plan.docs_root_input)) == temp.path() / "Docs");
        REQUIRE(snapshot_files(temp.path()) == before);
    }

    SECTION("non-eligible BlockedUntrusted and RequiresMigration settings short-circuit without prompting or writing") {
        TemporaryDirectory malformed("classic-bridge-intake-malformed");
        write_bytes(malformed.path() / "CLASSIC Settings.yaml", "CLASSIC_Settings: [\n");
        const auto before_malformed = snapshot_files(malformed.path());

        const auto malformed_plan = classic::scangame::plan_first_run_game_setup_intake(malformed.path().string());
        REQUIRE_FALSE(malformed_plan.should_prompt);
        REQUIRE(std::string(malformed_plan.base_revision).empty());
        REQUIRE(snapshot_files(malformed.path()) == before_malformed);

        TemporaryDirectory legacy("classic-bridge-intake-legacy");
        write_bytes(legacy.path() / "CLASSIC Settings.yaml", "CLASSIC_Settings:\n  Managed Game: Starfield\n");
        const auto before_legacy = snapshot_files(legacy.path());

        const auto legacy_plan = classic::scangame::plan_first_run_game_setup_intake(legacy.path().string());
        REQUIRE_FALSE(legacy_plan.should_prompt);
        REQUIRE(std::string(legacy_plan.base_revision).empty());
        REQUIRE(snapshot_files(legacy.path()) == before_legacy);
    }

    SECTION("scan-and-write publishes canonical hyphenated Game Setup Report") {
        TemporaryDirectory temp("classic-bridge-intake-report");
        seed_starfield_tree(temp.path(), true);

        const auto result = classic::scangame::run_game_setup_scan_and_write_report(temp.path().string());
        const std::string filename(result.report_filename);
        const std::string headline(result.headline);

        REQUIRE(result.report_written);
        REQUIRE(std::string(result.write_error).empty());
        REQUIRE(filename.rfind("GameFiles-", 0) == 0);
        REQUIRE(filename.ends_with(".md"));
        REQUIRE_FALSE(filename.ends_with("-AUTOSCAN.md"));
        REQUIRE(filename.find('_') == std::string::npos);
        const auto report_path = fs::path(std::string(result.report_path));
        REQUIRE(report_path.parent_path() == temp.path() / "Game Setup Reports");
        REQUIRE(fs::is_regular_file(report_path));
        REQUIRE(result.total_checks == 13u);
        REQUIRE(result.passed_checks + result.warning_checks + result.failed_checks +
                    result.action_required_checks + result.skipped_checks + result.unsupported_checks ==
                result.total_checks);
        REQUIRE(result.requires_attention);
        REQUIRE(std::string(result.severity) == "warning");
        REQUIRE(headline.rfind("Game Setup scan completed: 13 checks (issues found)", 0) == 0);
        REQUIRE(result.detail_lines.size() == 3u);
        REQUIRE_FALSE(std::string(result.report_body).empty());
    }

    SECTION("scan-and-write reports non-compliant unpacked DDS and BA2 DX10 texture dimensions") {
        TemporaryDirectory temp("classic-bridge-texture-compliance");
        seed_starfield_tree(temp.path(), true);

        auto append_u16_le = [](std::string& out, uint16_t v) {
            out.push_back(static_cast<char>(v & 0xFFu));
            out.push_back(static_cast<char>((v >> 8u) & 0xFFu));
        };
        auto append_u32_le = [](std::string& out, uint32_t v) {
            out.push_back(static_cast<char>(v & 0xFFu));
            out.push_back(static_cast<char>((v >> 8u) & 0xFFu));
            out.push_back(static_cast<char>((v >> 16u) & 0xFFu));
            out.push_back(static_cast<char>((v >> 24u) & 0xFFu));
        };
        auto append_u64_le = [&](std::string& out, uint64_t v) {
            append_u32_le(out, static_cast<uint32_t>(v & 0xFFFF'FFFFu));
            append_u32_le(out, static_cast<uint32_t>((v >> 32u) & 0xFFFF'FFFFu));
        };
        auto make_dds = [](uint32_t width, uint32_t height) {
            std::string bytes(128, '\0');
            bytes[0] = 'D';
            bytes[1] = 'D';
            bytes[2] = 'S';
            bytes[3] = ' ';
            auto put_u32 = [&](size_t off, uint32_t v) {
                bytes[off] = static_cast<char>(v & 0xFFu);
                bytes[off + 1] = static_cast<char>((v >> 8u) & 0xFFu);
                bytes[off + 2] = static_cast<char>((v >> 16u) & 0xFFu);
                bytes[off + 3] = static_cast<char>((v >> 24u) & 0xFFu);
            };
            put_u32(4, 124u);
            put_u32(8, 0x1007u);
            put_u32(12, height);
            put_u32(16, width);
            put_u32(76, 32u);
            put_u32(80, 0x4u);
            bytes[84] = 'D';
            bytes[85] = 'X';
            bytes[86] = 'T';
            bytes[87] = '5';
            return bytes;
        };

        const auto textures_dir = temp.path() / "Game" / "Data" / "Textures" / "armor";
        write_bytes(textures_dir / "valid_rect.dds", make_dds(1024u, 512u));
        write_bytes(textures_dir / "bad_odd.dds", make_dds(1023u, 511u));
        write_bytes(textures_dir / "bad_mod2.dds", make_dds(1022u, 512u));

        // Build a minimal 2-entry BA2 v7 DX10 archive (one valid 1024x1024, one invalid 1023x512).
        std::string ba2;
        const uint64_t string_table_offset = 24u + 2u * 24u;
        ba2.append("BTDX", 4);
        append_u32_le(ba2, 7u);
        ba2.append("DX10", 4);
        append_u32_le(ba2, 2u);
        append_u64_le(ba2, string_table_offset);
        auto append_dx10_entry = [&](uint32_t hash, uint16_t width, uint16_t height) {
            append_u32_le(ba2, hash);
            ba2.append("dds\0", 4);
            append_u32_le(ba2, 0x11223344u);
            ba2.push_back('\0');
            ba2.push_back('\0'); // chunk_count = 0
            append_u16_le(ba2, 24u);
            append_u16_le(ba2, height);
            append_u16_le(ba2, width);
            ba2.push_back(1);
            ba2.push_back(71);
            ba2.push_back(0);
            ba2.push_back(8);
        };
        append_dx10_entry(1u, 1024u, 1024u);
        append_dx10_entry(2u, 1023u, 512u);
        const std::string ok_name = "textures\\mod\\ok_square.dds";
        const std::string bad_name = "textures\\mod\\bad_width.dds";
        append_u16_le(ba2, static_cast<uint16_t>(ok_name.size()));
        ba2.append(ok_name);
        append_u16_le(ba2, static_cast<uint16_t>(bad_name.size()));
        ba2.append(bad_name);
        write_bytes(temp.path() / "Game" / "Data" / "Mod - Textures.ba2", ba2);

        const auto result = classic::scangame::run_game_setup_scan_and_write_report(temp.path().string());
        const std::string rendered(result.report_body);
        const std::string on_disk = read_bytes(fs::path(std::string(result.report_path)));

        REQUIRE(result.report_written);
        REQUIRE(result.requires_attention);
        REQUIRE(result.total_checks == 13u);
        REQUIRE(rendered.find("[failed] texture_dimensions:") != std::string::npos);
        REQUIRE(rendered.find("Data/Textures/armor/bad_odd.dds (1023x511") != std::string::npos);
        REQUIRE(rendered.find("Data/Textures/armor/bad_mod2.dds (1022x512") != std::string::npos);
        REQUIRE(rendered.find("Data/Mod - Textures.ba2 :: textures/mod/bad_width.dds (1023x512") != std::string::npos);
        REQUIRE(rendered.find("valid_rect.dds") == std::string::npos);
        REQUIRE(rendered.find("ok_square.dds") == std::string::npos);
        REQUIRE(on_disk.find("Data/Textures/armor/bad_odd.dds (1023x511") != std::string::npos);
        REQUIRE(on_disk.find("Data/Mod - Textures.ba2 :: textures/mod/bad_width.dds (1023x512") != std::string::npos);
    }

    SECTION("validate and normalize accepted paths enforce restricted docs and sync ini_folder") {
        TemporaryDirectory temp("classic-bridge-intake-paths");
        const auto restricted_docs = temp.path() / "AppData" / "Fallout4VR";
        fs::create_directories(restricted_docs);

        const auto validation = classic::scangame::validate_game_setup_paths(
            "Fallout4VR", false, "", true, restricted_docs.string());
        REQUIRE_FALSE(validation.is_valid);
        REQUIRE(std::string(validation.xse_loader_name) == "f4sevr_loader.exe");
        REQUIRE_FALSE(std::string(validation.docs_root_error).empty());

        const auto normalized = classic::scangame::normalize_accepted_game_setup_paths(
            "Fallout4VR", "VR", (temp.path() / "Game").string(), (temp.path() / "Docs").string(), "");
        REQUIRE(fs::path(std::string(normalized.game_root)) == temp.path() / "Game");
        REQUIRE(fs::path(std::string(normalized.game_executable)) == temp.path() / "Game" / "Fallout4VR.exe");
        REQUIRE(fs::path(std::string(normalized.documents_root)) == temp.path() / "Docs");
        REQUIRE(fs::path(std::string(normalized.ini_folder)) == temp.path() / "Docs");
    }
}

// ── report-catalog ──────────────────────────────────────────────────────────

TEST_CASE("CXX report_catalog discovers top-level AUTOSCAN reports newest-first and tracks session state",
          "[bridge][report-catalog]") {
    SECTION("populated directory filters non-reports, directories, nested files, and GameFiles reports without writing") {
        TemporaryDirectory temp("classic-bridge-reports-populated");
        const auto root = temp.path();
        fs::create_directories(root / "directory-AUTOSCAN.md");
        write_bytes(root / "old-AUTOSCAN.md", "old");
        write_bytes(root / "new-AUTOSCAN.md", "new");
        write_bytes(root / "GameFiles-2026-08-06-AUTOSCAN.md", "game setup");
        write_bytes(root / "notes.md", "note");
        write_bytes(root / "nested" / "deep-AUTOSCAN.md", "deep");

        const auto base_time = fs::file_time_type::clock::now() - std::chrono::hours(2);
        fs::last_write_time(root / "old-AUTOSCAN.md", base_time);
        fs::last_write_time(root / "new-AUTOSCAN.md", base_time + std::chrono::minutes(10));
        fs::last_write_time(root / "GameFiles-2026-08-06-AUTOSCAN.md", base_time + std::chrono::minutes(15));
        fs::last_write_time(root / "notes.md", base_time + std::chrono::minutes(20));
        fs::last_write_time(root / "nested" / "deep-AUTOSCAN.md", base_time + std::chrono::minutes(30));

        const auto before = snapshot_files(root);
        auto catalog = classic::files::report_catalog_new();
        rust::Vec<rust::String> dirs;
        dirs.push_back(rust::String(root.generic_string()));
        classic::files::report_catalog_set_directories(*catalog, dirs);

        const auto initial = classic::files::report_catalog_refresh(*catalog, "");

        std::vector<std::string> relative_reports;
        for (const auto& entry : initial.entries) {
            relative_reports.push_back(fs::relative(fs::path(std::string(entry.path)), root).generic_string());
            REQUIRE_FALSE(entry.is_new);
        }

        REQUIRE(relative_reports == std::vector<std::string>{"new-AUTOSCAN.md", "old-AUTOSCAN.md"});
        REQUIRE(initial.watchable_directories.size() == 1u);
        REQUIRE_FALSE(initial.selected_overwritten);
        REQUIRE_FALSE(initial.selected_disappeared);
        REQUIRE(snapshot_files(root) == before);

        const auto fresh_path = root / "fresh-AUTOSCAN.md";
        write_bytes(fresh_path, "fresh");
        fs::last_write_time(fresh_path, base_time + std::chrono::minutes(40));

        const auto after_new = classic::files::report_catalog_refresh(*catalog, "");
        REQUIRE(after_new.entries.size() == 3u);
        REQUIRE(std::string(after_new.entries[0].filename) == "fresh-AUTOSCAN.md");
        REQUIRE(after_new.entries[0].is_new);
        REQUIRE(classic::files::report_catalog_mark_read(*catalog, after_new.entries[0].path));

        const auto after_read = classic::files::report_catalog_refresh(*catalog, after_new.entries[0].path);
        REQUIRE_FALSE(after_read.entries[0].is_new);

        classic::files::report_catalog_remove_deleted(*catalog, after_new.entries[0].path);
        fs::remove(fresh_path);
        const auto after_delete = classic::files::report_catalog_refresh(*catalog, "");
        REQUIRE(after_delete.entries.size() == 2u);
    }

    SECTION("missing directory returns empty list and creates nothing") {
        TemporaryDirectory temp("classic-bridge-reports-missing");
        const auto missing = temp.path() / "missing";

        auto catalog = classic::files::report_catalog_new();
        rust::Vec<rust::String> dirs;
        dirs.push_back(rust::String(missing.generic_string()));
        classic::files::report_catalog_set_directories(*catalog, dirs);

        const auto refreshed = classic::files::report_catalog_refresh(*catalog, "");

        REQUIRE(refreshed.entries.empty());
        REQUIRE(refreshed.watchable_directories.empty());
        REQUIRE_FALSE(fs::exists(missing));
    }
}

// ── custom-scan-validation ──────────────────────────────────────────────────

TEST_CASE("CXX validate_custom_scan_folder enforces all core rules including Simplified Logs",
          "[bridge][custom-scan-validation]") {
    TemporaryDirectory temp("classic-bridge-custom-scan");
    const auto installation_root = temp.path() / "CLASSIC";
    const auto crash_logs = installation_root / "Crash Logs";
    const auto simplified_logs = installation_root / "Simplified Logs";
    const auto restricted = temp.path() / "Program Files" / "Mods";
    const auto regular_file = temp.path() / "not-a-dir.txt";

    fs::create_directories(crash_logs);
    fs::create_directories(simplified_logs);
    fs::create_directories(restricted);
    write_bytes(regular_file, "file");

    const auto root_str = installation_root.string();

    const auto rel = classic::scanner::validate_custom_scan_folder(root_str, "relative/logs");
    REQUIRE_FALSE(rel.is_valid);
    REQUIRE(std::string(rel.error_message).find("absolute") != std::string::npos);

    const auto missing =
        classic::scanner::validate_custom_scan_folder(root_str, (temp.path() / "missing").string());
    REQUIRE_FALSE(missing.is_valid);
    REQUIRE(std::string(missing.error_message).find("does not exist") != std::string::npos);

    const auto file = classic::scanner::validate_custom_scan_folder(root_str, regular_file.string());
    REQUIRE_FALSE(file.is_valid);
    REQUIRE(std::string(file.error_message).find("not a directory") != std::string::npos);

    const auto inside_crash = classic::scanner::validate_custom_scan_folder(root_str, crash_logs.string());
    REQUIRE_FALSE(inside_crash.is_valid);
    REQUIRE(std::string(inside_crash.error_message).find("Crash Logs") != std::string::npos);

    const auto inside_simplified =
        classic::scanner::validate_custom_scan_folder(root_str, simplified_logs.string());
    REQUIRE_FALSE(inside_simplified.is_valid);
    REQUIRE(std::string(inside_simplified.error_message).find("Simplified Logs") != std::string::npos);

    const auto restricted_res = classic::scanner::validate_custom_scan_folder(root_str, restricted.string());
    REQUIRE_FALSE(restricted_res.is_valid);
    REQUIRE(std::string(restricted_res.error_message).find("restricted") != std::string::npos);
}
