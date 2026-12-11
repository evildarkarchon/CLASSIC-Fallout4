// SPDX-License-Identifier: MIT
//
// Standalone Catch2 bridge tests for CXX-enrolled bridge surfaces that are
// exercised across the Rust/C++ boundary:
//   - config-operations (`classic::config::save_local_yaml_paths`)
//   - file-backups (`classic::files::backup_manager_*`)
//   - file-operations (`classic::files::write_file_string`)
//   - game-identity (`classic::shared::game_id_as_str`)
//   - game-setup-intake (`classic::scangame::run_game_setup_intake_from_user_settings`)
//   - report-discovery (`classic::files::discover_report_files`)
//   - xse-folder (`classic::xse::resolve_xse_log_for_scan`)

#include <catch2/catch_test_macros.hpp>

#include "rust/cxx.h"
#include "classic_cxx_bridge/config.h"
#include "classic_cxx_bridge/files.h"
#include "classic_cxx_bridge/scangame.h"
#include "classic_cxx_bridge/shared.h"
#include "classic_cxx_bridge/xse.h"

#include <algorithm>
#include <atomic>
#include <chrono>
#include <cstdint>
#include <filesystem>
#include <fstream>
#include <iterator>
#include <map>
#include <string>
#include <string_view>
#include <system_error>
#include <vector>

namespace {

namespace fs = std::filesystem;

/// Owns a unique temporary directory and removes it on destruction.
class TemporaryDirectory final {
public:
    explicit TemporaryDirectory(std::string_view prefix) {
        static std::atomic<std::uint64_t> counter{0};
        const auto tick = std::chrono::steady_clock::now().time_since_epoch().count();
        const auto seq = counter.fetch_add(1, std::memory_order_relaxed);
        path_ = fs::temp_directory_path() /
                (std::string(prefix) + "-" + std::to_string(tick) + "-" + std::to_string(seq));
        fs::create_directories(path_);
    }

    ~TemporaryDirectory() {
        std::error_code error;
        fs::remove_all(path_, error);
    }

    TemporaryDirectory(const TemporaryDirectory&) = delete;
    TemporaryDirectory& operator=(const TemporaryDirectory&) = delete;

    [[nodiscard]] const fs::path& path() const noexcept { return path_; }

private:
    fs::path path_;
};

/// Switches the process working directory for one test scope and restores it on exit.
class ScopedCurrentPath final {
public:
    explicit ScopedCurrentPath(const fs::path& path)
        : previous_(fs::current_path()) {
        fs::current_path(path);
    }

    ~ScopedCurrentPath() {
        std::error_code error;
        fs::current_path(previous_, error);
    }

    ScopedCurrentPath(const ScopedCurrentPath&) = delete;
    ScopedCurrentPath& operator=(const ScopedCurrentPath&) = delete;

private:
    fs::path previous_;
};

/// Writes exact UTF-8 bytes to `path`, creating parent directories as needed.
void write_bytes(const fs::path& path, std::string_view content) {
    fs::create_directories(path.parent_path());
    std::ofstream output(path, std::ios::binary | std::ios::trunc);
    REQUIRE(output.is_open());
    output.write(content.data(), static_cast<std::streamsize>(content.size()));
    output.close();
    REQUIRE(static_cast<bool>(output));
}

/// Reads exact binary bytes from `path`.
std::string read_bytes(const fs::path& path) {
    std::ifstream input(path, std::ios::binary);
    REQUIRE(input.is_open());
    return {std::istreambuf_iterator<char>(input), std::istreambuf_iterator<char>()};
}

/// Captures relative paths and exact bytes of every regular file under `root`.
std::map<std::string, std::string> snapshot_files(const fs::path& root) {
    std::map<std::string, std::string> files;
    for (const auto& entry : fs::recursive_directory_iterator(root)) {
        if (entry.is_regular_file()) {
            files.emplace(fs::relative(entry.path(), root).generic_string(), read_bytes(entry.path()));
        }
    }
    return files;
}

/// Minimal controlled Version_Registry YAML used by XSE log resolution tests.
constexpr std::string_view XSE_REGISTRY_YAML =
    "Version_Registry:\n"
    "  versions:\n"
    "    - id: FO4_OG\n"
    "      game: Fallout4\n"
    "      version: \"1.10.163\"\n"
    "      short_name: Fixture Standard\n"
    "      display_name: Fixture Standard Edition\n"
    "      docs_name: FixtureDocs\n"
    "      steam_id: 12345\n"
    "      is_vr: false\n"
    "      priority: 20\n"
    "      exe_hash: fixture-exe-hash\n"
    "      address_library:\n"
    "        filename: fixture-address.bin\n"
    "        format: bin\n"
    "        nexus_url: https://example.invalid/address\n"
    "      xse:\n"
    "        acronym: F4SE\n"
    "        full_name: Fixture Extender\n"
    "        compatible_version: \"0.6.23\"\n"
    "        loader: fixture_loader.exe\n"
    "        file_count: 1\n"
    "        script_hashes:\n"
    "          Fixture.pex: fixture-script-hash\n"
    "      crashgen_versions:\n"
    "        - version: \"1.2.3\"\n"
    "          name: Fixture Crashgen\n"
    "          acronym: FCG\n"
    "          dll_file: fixture.dll\n"
    "          description: Fixture diagnostics\n"
    "          download_url: https://example.invalid/crashgen\n"
    "    - id: FO4_VR\n"
    "      game: Fallout4\n"
    "      version: \"1.2.72.0\"\n"
    "      short_name: Fixture VR\n"
    "      display_name: Fixture VR Edition\n"
    "      docs_name: FixtureVRDocs\n"
    "      steam_id: 54321\n"
    "      is_vr: true\n"
    "      priority: 10\n"
    "      xse:\n"
    "        acronym: F4SEVR\n"
    "        full_name: Fixture VR Extender\n"
    "        compatible_version: \"0.6.23\"\n"
    "        loader: f4sevr_loader.exe\n"
    "        file_count: 0\n"
    "        script_hashes: {}\n"
    "  unknown_version_handling:\n"
    "    strategy: nearest_match\n"
    "    log_level: warning\n"
    "    defaults:\n"
    "      Fallout4: FO4_OG\n";

} // namespace

// ── config-operations ───────────────────────────────────────────────────────

TEST_CASE("CXX save_local_yaml_paths creates, updates selectively, and no-ops when empty",
          "[bridge][config-operations]") {
    SECTION("creates local.yaml when both paths are supplied") {
        TemporaryDirectory temp("classic-bridge-config-create");
        const auto local_yaml = temp.path() / "local.yaml";

        classic::config::save_local_yaml_paths(local_yaml.string(), "D:/Games/Fallout4", "D:/Docs");

        REQUIRE(snapshot_files(temp.path()) ==
                std::map<std::string, std::string>{
                    {"local.yaml",
                     "---\nGame_Info:\n  Root_Folder_Game: \"D:/Games/Fallout4\"\n  Root_Folder_Docs: \"D:/Docs\""}});
    }

    SECTION("preserves unrelated keys, omitted fields, and sibling malformed settings") {
        TemporaryDirectory temp("classic-bridge-config-preserve");
        const auto local_yaml = temp.path() / "local.yaml";
        write_bytes(local_yaml,
                    "Unrelated: keep\n"
                    "Game_Info:\n"
                    "  Root_Folder_Game: C:/Games/Old\n"
                    "  Root_Folder_Docs: C:/Docs/Existing\n");
        write_bytes(temp.path() / "CLASSIC Settings.yaml", "{malformed settings sentinel");

        classic::config::save_local_yaml_paths(local_yaml.string(), "D:/Games/Fallout4", "");

        REQUIRE(snapshot_files(temp.path()) ==
                std::map<std::string, std::string>{
                    {"CLASSIC Settings.yaml", "{malformed settings sentinel"},
                    {"local.yaml",
                     "---\nUnrelated: keep\nGame_Info:\n  Root_Folder_Docs: \"C:/Docs/Existing\"\n"
                     "  Root_Folder_Game: \"D:/Games/Fallout4\""}});
    }

    SECTION("writes nothing when both paths are empty") {
        TemporaryDirectory temp("classic-bridge-config-noop");
        const auto local_yaml = temp.path() / "local.yaml";

        classic::config::save_local_yaml_paths(local_yaml.string(), "", "");

        REQUIRE(snapshot_files(temp.path()).empty());
    }
}

// ── file-backups ────────────────────────────────────────────────────────────

TEST_CASE("CXX BackupManager creates, restores, and removes managed XSE backups", "[bridge][file-backups]") {
    SECTION("managed backup lifecycle creates copy and restores mutated source") {
        TemporaryDirectory temp("classic-bridge-backups-managed");
        const auto source = temp.path() / "f4se_fixture.dll";
        write_bytes(source, "original bytes\n");
        write_bytes(temp.path() / "sentinel.txt", "keep\n");

        auto manager = classic::files::backup_manager_new(temp.path().string());
        REQUIRE_FALSE(classic::files::backup_manager_exists(*manager, "xse"));

        const std::string created(classic::files::backup_manager_create(*manager, "xse"));
        REQUIRE(created == "Backed up 1 files");
        REQUIRE(classic::files::backup_manager_exists(*manager, "xse"));
        REQUIRE(read_bytes(temp.path() / "CLASSIC_Backups" / "XSE_Backup" / "f4se_fixture.dll") == "original bytes\n");

        write_bytes(source, "changed\n");
        REQUIRE(classic::files::backup_manager_restore(*manager, "xse") == 1u);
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

        auto manager = classic::files::backup_manager_new(temp.path().string());
        (void)classic::files::backup_manager_create(*manager, "xse");
        write_bytes(source, "changed\n");
        REQUIRE(classic::files::backup_manager_restore(*manager, "xse") == 1u);

        classic::files::backup_manager_remove(*manager, "xse");

        REQUIRE_FALSE(classic::files::backup_manager_exists(*manager, "xse"));
        REQUIRE(snapshot_files(temp.path()) ==
                std::map<std::string, std::string>{
                    {"f4se_fixture.dll", "original bytes\n"},
                    {"sentinel.txt", "keep\n"}});
    }
}

// ── file-operations ─────────────────────────────────────────────────────────

TEST_CASE("CXX write_file_string creates, truncates, and reports I/O errors cleanly", "[bridge][file-operations]") {
    SECTION("writes a new text file without disturbing siblings") {
        TemporaryDirectory temp("classic-bridge-file-write-new");
        write_bytes(temp.path() / "sentinel.txt", "keep");

        classic::files::write_file_string((temp.path() / "output.txt").string(), "hello world\n");

        REQUIRE(snapshot_files(temp.path()) ==
                std::map<std::string, std::string>{
                    {"output.txt", "hello world\n"},
                    {"sentinel.txt", "keep"}});
    }

    SECTION("replaces an existing file with empty content") {
        TemporaryDirectory temp("classic-bridge-file-write-replace");
        write_bytes(temp.path() / "output.txt", "old");
        write_bytes(temp.path() / "sentinel.txt", "keep");

        classic::files::write_file_string((temp.path() / "output.txt").string(), "");

        REQUIRE(snapshot_files(temp.path()) ==
                std::map<std::string, std::string>{
                    {"output.txt", ""},
                    {"sentinel.txt", "keep"}});
    }

    SECTION("throws rust::Error with I/O error prefix when parent directory is missing") {
        TemporaryDirectory temp("classic-bridge-file-write-missing");
        write_bytes(temp.path() / "sentinel.txt", "keep");
        const auto before = snapshot_files(temp.path());

        bool caught_io_error = false;
        try {
            classic::files::write_file_string((temp.path() / "absent" / "output.txt").string(), "must not appear");
        } catch (const rust::Error& error) {
            caught_io_error = std::string_view(error.what()).starts_with("I/O error: ");
        }

        REQUIRE(caught_io_error);
        REQUIRE(snapshot_files(temp.path()) == before);
    }
}

// ── game-identity ───────────────────────────────────────────────────────────

TEST_CASE("CXX game_id_as_str returns stable tokens for every GameId variant", "[bridge][game-identity]") {
    REQUIRE(std::string(classic::shared::game_id_as_str(classic::shared::GameId::Fallout4)) == "Fallout4");
    REQUIRE(std::string(classic::shared::game_id_as_str(classic::shared::GameId::Fallout4VR)) == "Fallout4VR");
    REQUIRE(std::string(classic::shared::game_id_as_str(classic::shared::GameId::Skyrim)) == "Skyrim");
    REQUIRE(std::string(classic::shared::game_id_as_str(classic::shared::GameId::Starfield)) == "Starfield");
}

// ── game-setup-intake ───────────────────────────────────────────────────────

TEST_CASE("CXX run_game_setup_intake_from_user_settings reports checks and read-only path proposals",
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

    SECTION("explicit saved setup paths emit zero path proposals and leave files unchanged") {
        TemporaryDirectory temp("classic-bridge-intake-explicit");
        seed_starfield_tree(temp.path(), true);
        const auto before = snapshot_files(temp.path());

        const auto result = classic::scangame::run_game_setup_intake_from_user_settings(temp.path().string(), "");
        const std::string report(result.rendered_report);

        REQUIRE(std::string(result.status) == "ready");
        REQUIRE(result.has_errors);
        REQUIRE(result.total_checks == 12u);
        REQUIRE(result.failed_checks == 1u);
        REQUIRE(result.action_count == 0u);
        REQUIRE(result.path_update_count == 0u);
        REQUIRE(result.path_updates.empty());
        REQUIRE(fs::path(std::string(result.game_root)) == temp.path() / "Game");
        REQUIRE(fs::path(std::string(result.docs_root)) == temp.path() / "Docs");
        REQUIRE(fs::path(std::string(result.game_executable)) == temp.path() / "Game" / "Starfield.exe");
        REQUIRE(report.find("Game Setup Intake: Starfield") != std::string::npos);
        REQUIRE(report.find("[unsupported] registry_metadata:") != std::string::npos);
        REQUIRE(report.find("[warning] executable_version:") != std::string::npos);
        REQUIRE(report.find("[passed] documents_folder:") != std::string::npos);
        REQUIRE(report.find("[failed] xse_loader:") != std::string::npos);
        REQUIRE(snapshot_files(temp.path()) == before);
    }

    SECTION("omitted game root produces a game_root path proposal without writing to disk") {
        TemporaryDirectory temp("classic-bridge-intake-proposal");
        seed_starfield_tree(temp.path(), false);
        const auto before = snapshot_files(temp.path());

        const auto result = classic::scangame::run_game_setup_intake_from_user_settings(temp.path().string(), "");

        REQUIRE(std::string(result.status) == "ready");
        REQUIRE(result.has_errors);
        REQUIRE(result.total_checks == 12u);
        REQUIRE(result.failed_checks == 1u);
        REQUIRE(result.action_count == 0u);
        REQUIRE(result.path_update_count == 1u);
        REQUIRE(result.path_updates.size() == 1u);
        REQUIRE(std::string(result.path_updates[0].kind) == "game_root");
        REQUIRE(fs::path(std::string(result.path_updates[0].path)) == temp.path() / "Game");
        REQUIRE(fs::path(std::string(result.game_root)) == temp.path() / "Game");
        REQUIRE(snapshot_files(temp.path()) == before);
    }
}

// ── report-discovery ────────────────────────────────────────────────────────

TEST_CASE("CXX discover_report_files returns top-level AUTOSCAN reports newest-first without writing",
          "[bridge][report-discovery]") {
    SECTION("populated directory filters non-reports, directories, and nested files") {
        TemporaryDirectory temp("classic-bridge-reports-populated");
        const auto root = temp.path();
        fs::create_directories(root / "directory-AUTOSCAN.md");
        write_bytes(root / "old-AUTOSCAN.md", "old");
        write_bytes(root / "new-AUTOSCAN.md", "new");
        write_bytes(root / "notes.md", "note");
        write_bytes(root / "nested" / "deep-AUTOSCAN.md", "deep");

        const auto base_time = fs::file_time_type::clock::now() - std::chrono::hours(2);
        fs::last_write_time(root / "old-AUTOSCAN.md", base_time);
        fs::last_write_time(root / "new-AUTOSCAN.md", base_time + std::chrono::minutes(10));
        fs::last_write_time(root / "notes.md", base_time + std::chrono::minutes(20));
        fs::last_write_time(root / "nested" / "deep-AUTOSCAN.md", base_time + std::chrono::minutes(30));

        const auto before = snapshot_files(root);
        const auto discovered = classic::files::discover_report_files(root.generic_string());

        std::vector<std::string> relative_reports;
        for (const auto& entry : discovered) {
            relative_reports.push_back(fs::relative(fs::path(std::string(entry)), root).generic_string());
        }

        REQUIRE(relative_reports == std::vector<std::string>{"new-AUTOSCAN.md", "old-AUTOSCAN.md"});
        REQUIRE(snapshot_files(root) == before);
    }

    SECTION("missing directory returns empty list and creates nothing") {
        TemporaryDirectory temp("classic-bridge-reports-missing");
        const auto missing = temp.path() / "missing";

        const auto discovered = classic::files::discover_report_files(missing.generic_string());

        REQUIRE(discovered.empty());
        REQUIRE_FALSE(fs::exists(missing));
    }
}

// ── xse-folder ──────────────────────────────────────────────────────────────

TEST_CASE("CXX resolve_xse_log_for_scan honors game, precedence, absence, and inspection errors",
          "[bridge][xse-folder]") {
    auto normalize = [](const rust::String& value) {
        std::string text(value);
        std::replace(text.begin(), text.end(), '\\', '/');
        return text;
    };

    SECTION("Fallout 4 selects f4se.log over f4sevr.log in configured docs") {
        TemporaryDirectory temp("classic-bridge-xse-fo4");
        write_bytes(temp.path() / "CLASSIC Main.yaml", XSE_REGISTRY_YAML);
        write_bytes(temp.path() / "configured-docs" / "F4SE" / "f4se.log", "");
        write_bytes(temp.path() / "configured-docs" / "F4SE" / "f4sevr.log", "");

        const ScopedCurrentPath cwd(temp.path());
        const auto log = normalize(
            classic::xse::resolve_xse_log_for_scan(temp.path().string(), "Fallout4", "OG", "configured-docs"));
        REQUIRE(log == "configured-docs/F4SE/f4se.log");
    }

    SECTION("Fallout 4 VR selects f4sevr.log over f4se.log in configured docs") {
        TemporaryDirectory temp("classic-bridge-xse-vr");
        write_bytes(temp.path() / "CLASSIC Main.yaml", XSE_REGISTRY_YAML);
        write_bytes(temp.path() / "configured-docs" / "F4SE" / "f4se.log", "");
        write_bytes(temp.path() / "configured-docs" / "F4SE" / "f4sevr.log", "");

        const ScopedCurrentPath cwd(temp.path());
        const auto log = normalize(
            classic::xse::resolve_xse_log_for_scan(temp.path().string(), "Fallout4VR", "VR", "configured-docs"));
        REQUIRE(log == "configured-docs/F4SE/f4sevr.log");
    }

    SECTION("explicit Docs_Folder_XSE in Local.yaml overrides configured docs") {
        TemporaryDirectory temp("classic-bridge-xse-explicit");
        write_bytes(temp.path() / "CLASSIC Main.yaml", XSE_REGISTRY_YAML);
        write_bytes(temp.path() / "CLASSIC Fallout4 Local.yaml",
                    "Game_Info:\n"
                    "  Docs_Folder_XSE: \" explicit-xse \"\n"
                    "  Root_Folder_Docs: local-docs\n");
        write_bytes(temp.path() / "explicit-xse" / "f4se.log", "");
        write_bytes(temp.path() / "configured-docs" / "F4SE" / "f4se.log", "");

        const ScopedCurrentPath cwd(temp.path());
        const auto log = normalize(
            classic::xse::resolve_xse_log_for_scan(temp.path().string(), "Fallout4", "OG", "configured-docs"));
        REQUIRE(log == "explicit-xse/f4se.log");
    }

    SECTION("Local.yaml Root_Folder_Docs takes precedence even when its log is absent") {
        TemporaryDirectory temp("classic-bridge-xse-precedence-missing");
        write_bytes(temp.path() / "CLASSIC Main.yaml", XSE_REGISTRY_YAML);
        write_bytes(temp.path() / "CLASSIC Fallout4 Local.yaml",
                    "Game_Info:\n"
                    "  Docs_Folder_XSE: \" \"\n"
                    "  Root_Folder_Docs: local-docs\n");
        write_bytes(temp.path() / "configured-docs" / "F4SE" / "f4se.log", "");

        const ScopedCurrentPath cwd(temp.path());
        const auto log = normalize(
            classic::xse::resolve_xse_log_for_scan(temp.path().string(), "Fallout4", "OG", "configured-docs"));
        REQUIRE(log.empty());
    }

    SECTION("missing log returns empty string") {
        TemporaryDirectory temp("classic-bridge-xse-missing");
        write_bytes(temp.path() / "CLASSIC Main.yaml", XSE_REGISTRY_YAML);

        const ScopedCurrentPath cwd(temp.path());
        const auto log = normalize(
            classic::xse::resolve_xse_log_for_scan(temp.path().string(), "Fallout4", "OG", "configured-docs"));
        REQUIRE(log.empty());
    }

    SECTION("uninspectable NUL path raises rust::Error with cannot inspect XSE log prefix") {
        TemporaryDirectory temp("classic-bridge-xse-uninspectable");
        write_bytes(temp.path() / "CLASSIC Main.yaml", XSE_REGISTRY_YAML);
        write_bytes(temp.path() / "CLASSIC Fallout4 Local.yaml",
                    "Game_Info:\n"
                    "  Docs_Folder_XSE: \"bad\\0xse\"\n");

        const ScopedCurrentPath cwd(temp.path());
        bool caught_inspect_error = false;
        try {
            (void)classic::xse::resolve_xse_log_for_scan(temp.path().string(), "Fallout4", "OG", "configured-docs");
        } catch (const rust::Error& error) {
            caught_inspect_error = std::string_view(error.what()).starts_with("cannot inspect XSE log ");
        }
        REQUIRE(caught_inspect_error);
    }
}
