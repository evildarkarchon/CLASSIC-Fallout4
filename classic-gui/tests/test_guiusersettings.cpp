#include "app/mainwindow.h"
#include "app/pathdialog.h"
#include "app/settingsdialog.h"
#include "controllers/backupcontroller.h"
#include "controllers/gamefilescontroller.h"
#include "controllers/scancontroller.h"
#include "core/guiusersettings.h"
#include "core/rust_qt_bridge.h"
#include "core/signalhub.h"
#include "widgets/reportlistwidget.h"

#include "classic_cxx_bridge/scangame.h"

#include <QDir>
#include <QEventLoop>
#include <QFile>
#include <QLabel>
#include <QLineEdit>
#include <QListWidget>
#include <QMessageBox>
#include <QProgressBar>
#include <QPushButton>
#include <QSet>
#include <QSignalSpy>
#include <QTabWidget>
#include <QTemporaryDir>
#include <QTimer>
#include <QtTest>

namespace {

/// Captures `qWarning` messages during a test scope and restores the prior handler on exit.
struct ScopedQtWarningCapture {
    inline static QStringList* activeWarnings = nullptr;
    QtMessageHandler previous = nullptr;
    QStringList warnings;

    ScopedQtWarningCapture()
    {
        activeWarnings = &warnings;
        previous = qInstallMessageHandler([](QtMsgType type, const QMessageLogContext&, const QString& msg) {
            if (type == QtWarningMsg && activeWarnings != nullptr) {
                activeWarnings->append(msg);
            }
        });
    }

    ~ScopedQtWarningCapture()
    {
        qInstallMessageHandler(previous);
        activeWarnings = nullptr;
    }

    ScopedQtWarningCapture(const ScopedQtWarningCapture&) = delete;
    ScopedQtWarningCapture& operator=(const ScopedQtWarningCapture&) = delete;
};

/// Writes one current-schema User Settings fixture into a temporary CLASSIC root.
void writeSettings(const QString& root, const QByteArray& content)
{
    QFile file(root + QStringLiteral("/CLASSIC Settings.yaml"));
    QVERIFY(file.open(QIODevice::WriteOnly | QIODevice::Truncate));
    QCOMPARE(file.write(content), content.size());
}

/// Returns every regular backup file written under `CLASSIC Backup/User Settings/Migrations`.
QStringList migrationBackupFiles(const QString& root)
{
    const QDir dir(root + QStringLiteral("/CLASSIC Backup/User Settings/Migrations"));
    if (!dir.exists()) {
        return {};
    }
    QStringList files;
    for (const QFileInfo& entry : dir.entryInfoList(QDir::Files | QDir::NoDotAndDotDot)) {
        files.append(entry.absoluteFilePath());
    }
    return files;
}

/// Returns a complete GUI-editable fixture with preservation-sensitive content.
QByteArray completeSettings()
{
    return QByteArrayLiteral("schema_version: \"1.0\"\n"
                             "CLASSIC_Settings:\n"
                             "  Update Check: true\n"
                             "  Update Source: GitHub\n"
                             "  Managed Game: Fallout4\n"
                             "  Game Version: Original\n"
                             "  Game Folder Path: C:/Games/Fallout4\n"
                             "  Game EXE Path: C:/Games/Fallout4/Fallout4.exe\n"
                             "  Documents Folder Path: C:/Users/Test/Documents/My Games/Fallout4\n"
                             "  INI Folder Path: C:/Users/Test/Documents/My Games/Fallout4\n"
                             "  FCX Mode: false\n"
                             "  Simplify Logs: false\n"
                             "  Show Statistics: true\n"
                             "  Show FormID Values: false\n"
                             "  Move Unsolved Logs: true\n"
                             "  Unsolved Logs Destination: null\n"
                             "  SCAN Custom Path: D:/Crash Logs\n"
                             "  Max Concurrent Scans: 2\n"
                             "  Audio Notifications: [preserve, invalid]\n"
                             "  FormID Databases:\n"
                             "    Fallout4:\n"
                             "      - databases/original.db\n"
                             "    Skyrim:\n"
                             "      - databases/skyrim.db\n"
                             "  Future Setting:\n"
                             "    keep: true\n"
                             "UI:\n"
                             "  preferences:\n"
                             "    auto_switch_after_scan: true\n"
                             "  window_geometry:\n"
                             "    main_tab:\n"
                             "      maximized: false\n"
                             "      width: 640\n"
                             "      height: 500\n"
                             "      future_leaf: retained\n"
                             "    results_tab:\n"
                             "      maximized: true\n"
                             "      width: 750\n"
                             "      height: 450\n"
                             "  community_frontend:\n"
                             "    theme: amber\n");
}

} // namespace

class GuiUserSettingsTests : public QObject {
    Q_OBJECT

private slots:
    void open_returns_every_gui_group_from_one_revision();
    void accepted_changes_commit_as_one_preservation_aware_update();
    void invalid_change_rejects_every_requested_field_without_writing();
    void stale_revision_reports_actionable_conflict_without_overwrite();
    void malformed_concurrent_change_still_reports_revision_conflict();
    /// A stale geometry transition replays once in Rust and refreshes the Qt snapshot after commit.
    void frontend_transition_retries_once_and_refreshes_the_consumed_snapshot();
    /// Opening current Fallout 4 and Fallout 4 VR settings projects scan rows read-only without writing.
    void open_projects_fallout4_and_vr_formid_databases_without_mutating_file();
    /// Reading a missing document creates no file, while commit("missing") bootstraps and conflicts if already present.
    void missing_open_does_not_create_file_and_commit_missing_bootstraps_or_conflicts();
    /// Opening a current document projects every saved Game Setup path byte-for-byte.
    void open_projects_every_saved_setup_path();
    /// Opening projects resolvedPapyrusLog from explicit override, Documents Folder fallback, or absent.
    void open_projects_resolved_papyrus_log_override_fallback_and_absent();
    /// Accepting all Game Setup paths persists them through one atomic User Settings Update.
    void accepted_paths_commit_as_one_user_settings_update();
    /// One explicit remembered-path action leaves every unselected path unchanged.
    void one_remembered_path_action_preserves_the_other_displayed_path();
    /// Rejected path updates preserve their diagnostic code and message for GUI feedback.
    void rejected_path_update_preserves_its_field_diagnostic();
    /// Malformed settings expose degraded state and diagnostics without rewriting bytes.
    void malformed_settings_expose_degraded_diagnostics_without_writing();
    /// Both settings commits and window geometry transitions preserve top-level unknowns and refresh revisions.
    void commit_and_geometry_transition_preserve_top_level_unknowns_and_refresh_revision();
    /// Fresh Installation Root silently bootstraps canonical User Settings once via prepareInteractiveStartup.
    void prepare_interactive_startup_silently_bootstraps_fresh_root_once();
    /// Legacy-shape and legacy-location documents migrate before bootstrap and reopen canonical.
    void prepare_interactive_startup_migrates_legacy_before_bootstrap();
    /// Malformed and future-major documents stay untouched and expose degraded snapshot diagnostics.
    void prepare_interactive_startup_leaves_degraded_documents_untouched_with_diagnostics();
    /// Unwritable missing root reports failed bootstrap diagnostics and falls back to published defaults.
    void prepare_interactive_startup_reports_failed_bootstrap_with_published_defaults_on_unwritable_root();
    /// Validation metadata projects core limits and ordered Vocabulary options.
    void validation_metadata_and_absolute_path_delegate_to_core_rules();
    /// Single-pass first-run planner skips non-eligible settings without writing to disk.
    void first_run_intake_planner_skips_non_eligible_settings_read_only();
    /// Unified Qt intake dialog renders human labels, Detected badges, live XSE status, both-valid Save gating,
    /// non-destructive Skip, and normalizes commits against saved existing_game_executable.
    void unified_game_setup_intake_dialog_validates_live_and_commits_with_saved_exe();
    /// MainWindow File Backup actions target saved gameRoot from the live startup User Settings
    /// snapshot even when first-run intake does not prompt.
    void mainwindow_startup_seeds_backup_controller_game_root_without_intake_prompt();
    /// MainWindow startup emits qWarning only for Warning logEntries and stays silent on Info entries.
    void mainwindow_startup_logs_only_warning_startup_entries_via_qwarning();
    /// Post-startup SignalHub::settingsChanged runs read-only reload, updates downstream state,
    /// preserves active window geometry, and never re-bootstraps a deleted User Settings document.
    void mainwindow_reload_is_read_only_and_preserves_active_window_geometry();
    /// Accepting SettingsDialog emits settingsChanged once without direct reload duplication,
    /// warning once on degraded User Settings without modifying malformed bytes on disk.
    void mainwindow_settings_accept_and_reload_warn_once_on_degraded_settings();
    /// Accepting first-run Game Setup Intake commits paths and refreshes all downstream
    /// consumers (live File Backup snapshot and ResultsController) via reloadSettings().
    void mainwindow_first_run_intake_commit_refreshes_downstream_via_reload_settings();
    /// Clicking File Backup actions runs asynchronously without blocking the event loop,
    /// disables all 13 File Backup tab controls while in flight, pulses the idle progress bar,
    /// and restores controls and idle progress bar on completion or error.
    void mainwindow_file_backup_disables_all_13_controls_pulses_progress_and_stays_responsive();
    /// Running a File Backup operation while a Crash Log Scan Run or Game Setup Report scan
    /// owns the unified status-bar progress bar leaves the active scan's range and value intact.
    void mainwindow_file_backup_preserves_active_scan_progress_bar();
};

void GuiUserSettingsTests::open_returns_every_gui_group_from_one_revision()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    writeSettings(root.path(), completeSettings());

    const auto snapshot = classic::gui::GuiUserSettings::open(root.path());

    QVERIFY(snapshot.update.updateCheck);
    QCOMPARE(snapshot.update.updateSource, QStringLiteral("GitHub"));
    QVERIFY(snapshot.frontend.autoSwitchAfterScan);
    const auto mainGeometry = snapshot.frontend.windowGeometry.value(classic::gui::GuiWindow::Main);
    QCOMPARE(mainGeometry.width, 640);
    QCOMPARE(mainGeometry.height, 500);
    QVERIFY(!mainGeometry.maximized);
    QCOMPARE(snapshot.scan.gameVersion, QStringLiteral("Original"));
    QVERIFY(snapshot.scan.showStatistics);
    QCOMPARE(snapshot.scan.maxConcurrentScans, 2);
    QCOMPARE(snapshot.scan.scanFormIdDatabases.value(QStringLiteral("Fallout4")),
             QStringList{QStringLiteral("databases/original.db")});
    QCOMPARE(snapshot.gameSetup.gameRoot.value(), QStringLiteral("C:/Games/Fallout4"));
    QVERIFY(snapshot.revision.startsWith(QStringLiteral("sha256:")));
}

void GuiUserSettingsTests::accepted_changes_commit_as_one_preservation_aware_update()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    writeSettings(root.path(), completeSettings());
    const auto before = classic::gui::GuiUserSettings::open(root.path());

    classic::gui::GuiUserSettingsChanges changes;
    changes.updateCheck = false;
    changes.autoSwitchAfterScan = false;
    changes.gameVersion = QStringLiteral("NextGen");
    changes.fcxMode = true;
    changes.simplifyLogs = true;
    changes.formIdValueLookup = true;
    changes.moveUnsolvedLogs = false;
    changes.unsolvedLogsDestination = {true, QStringLiteral("E:/Unsolved")};
    changes.maxConcurrentScans = 8;
    changes.gameRoot = {true, QStringLiteral("E:/Games/Fallout4")};
    changes.gameExecutable = {true, QStringLiteral("E:/Games/Fallout4/Fallout4.exe")};
    changes.documentsRoot = {true, QStringLiteral("E:/Documents/Fallout4")};
    changes.iniFolder = {true, QStringLiteral("E:/Documents/Fallout4")};
    changes.modsRoot = {true, QStringLiteral("E:/Mods/Fallout4")};
    changes.customScanInput = {true, QStringLiteral("E:/CustomLogs")};
    changes.formIdDatabaseSave =
        classic::gui::GuiFormIdDatabaseSave{QStringLiteral("Fallout4"), {QStringLiteral("databases/replacement.db")}};

    const auto outcome = classic::gui::GuiUserSettings::commit(root.path(), before.revision, changes);

    QCOMPARE(outcome.status, QStringLiteral("committed"));
    const auto after = classic::gui::GuiUserSettings::open(root.path());
    QVERIFY(!after.update.updateCheck);
    QVERIFY(!after.frontend.autoSwitchAfterScan);
    QCOMPARE(after.scan.gameVersion, QStringLiteral("NextGen"));
    QVERIFY(after.scan.fcxMode);
    QVERIFY(after.scan.simplifyLogs);
    QVERIFY(after.scan.formIdValueLookup);
    QVERIFY(!after.scan.moveUnsolvedLogs);
    QCOMPARE(after.scan.unsolvedLogsDestination.value(), QStringLiteral("E:/Unsolved"));
    QCOMPARE(after.scan.customScanInput.value(), QStringLiteral("E:/CustomLogs"));
    QCOMPARE(after.scan.maxConcurrentScans, 8);
    QCOMPARE(after.gameSetup.modsRoot.value(), QStringLiteral("E:/Mods/Fallout4"));
    QCOMPARE(QDir::fromNativeSeparators(after.gameSetup.resolvedPapyrusLog.value()),
             QStringLiteral("E:/Documents/Fallout4/Logs/Script/Papyrus.0.log"));
    QCOMPARE(after.scan.scanFormIdDatabases.value(QStringLiteral("Fallout4")),
             QStringList{QStringLiteral("databases/replacement.db")});
    QCOMPARE(after.scan.scanFormIdDatabases.value(QStringLiteral("Skyrim")),
             QStringList{QStringLiteral("databases/skyrim.db")});

    QFile persisted(root.filePath(QStringLiteral("CLASSIC Settings.yaml")));
    QVERIFY(persisted.open(QIODevice::ReadOnly));
    const QByteArray content = persisted.readAll();
    QVERIFY(content.contains("INI Folder Path:"));
    QVERIFY(content.contains("E:/Documents/Fallout4"));
    QVERIFY(content.contains("Future Setting:"));
    QVERIFY(content.contains("keep: true"));
    QVERIFY(content.contains("Audio Notifications:"));
    QVERIFY(content.contains("- preserve"));
    QVERIFY(content.contains("community_frontend:"));
    QVERIFY(content.contains("theme: amber"));
    QVERIFY(content.contains("future_leaf: retained"));
}

void GuiUserSettingsTests::invalid_change_rejects_every_requested_field_without_writing()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    writeSettings(root.path(), completeSettings());
    const QByteArray bytesBefore = completeSettings();
    const auto snapshot = classic::gui::GuiUserSettings::open(root.path());
    classic::gui::GuiUserSettingsChanges changes;
    changes.updateCheck = false;
    changes.unsolvedLogsDestination = {true, QStringLiteral("relative/path")};

    const auto outcome = classic::gui::GuiUserSettings::commit(root.path(), snapshot.revision, changes);

    QCOMPARE(outcome.status, QStringLiteral("rejected"));
    QCOMPARE(outcome.diagnostics.size(), std::size_t{1});
    QCOMPARE(outcome.diagnostics.front().code, QStringLiteral("invalid_path_unsolved_logs_destination"));
    QVERIFY(!outcome.diagnostics.front().message.isEmpty());
    QFile persisted(root.filePath(QStringLiteral("CLASSIC Settings.yaml")));
    QVERIFY(persisted.open(QIODevice::ReadOnly));
    QCOMPARE(persisted.readAll(), bytesBefore);
}

void GuiUserSettingsTests::stale_revision_reports_actionable_conflict_without_overwrite()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    writeSettings(root.path(), completeSettings());
    const auto stale = classic::gui::GuiUserSettings::open(root.path());
    classic::gui::GuiUserSettingsChanges first;
    first.maxConcurrentScans = 4;
    QCOMPARE(classic::gui::GuiUserSettings::commit(root.path(), stale.revision, first).status,
             QStringLiteral("committed"));
    const auto newer = classic::gui::GuiUserSettings::open(root.path());

    classic::gui::GuiUserSettingsChanges second;
    second.updateCheck = false;
    const auto outcome = classic::gui::GuiUserSettings::commit(root.path(), stale.revision, second);

    QCOMPARE(outcome.status, QStringLiteral("conflict"));
    QCOMPARE(outcome.expectedRevision, stale.revision);
    QCOMPARE(outcome.actualRevision, newer.revision);
    const auto current = classic::gui::GuiUserSettings::open(root.path());
    QCOMPARE(current.scan.maxConcurrentScans, 4);
    QVERIFY(current.update.updateCheck);
}

void GuiUserSettingsTests::malformed_concurrent_change_still_reports_revision_conflict()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    writeSettings(root.path(), completeSettings());
    const auto stale = classic::gui::GuiUserSettings::open(root.path());
    writeSettings(root.path(), QByteArrayLiteral("schema_version: [malformed\n"));
    classic::gui::GuiUserSettingsChanges changes;
    changes.maxConcurrentScans = 12;

    const auto outcome = classic::gui::GuiUserSettings::commit(root.path(), stale.revision, changes);

    QCOMPARE(outcome.status, QStringLiteral("conflict"));
    QCOMPARE(outcome.expectedRevision, stale.revision);
    QVERIFY(!outcome.actualRevision.isEmpty());
}

void GuiUserSettingsTests::frontend_transition_retries_once_and_refreshes_the_consumed_snapshot()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    writeSettings(root.path(), completeSettings());
    auto displayed = classic::gui::GuiUserSettings::open(root.path());

    classic::gui::GuiUserSettingsChanges concurrentChange;
    concurrentChange.maxConcurrentScans = 6;
    QCOMPARE(classic::gui::GuiUserSettings::commit(root.path(), displayed.revision, concurrentChange).status,
             QStringLiteral("committed"));

    const classic::gui::GuiWindowGeometryChange acceptedTransition{classic::gui::GuiWindow::Main, {true, 1440, 900}};
    const auto outcome =
        classic::gui::GuiUserSettings::commitFrontendTransition(root.path(), displayed, acceptedTransition);

    QCOMPARE(outcome.status, QStringLiteral("committed"));
    QCOMPARE(displayed.scan.maxConcurrentScans, 6);
    const auto geometry = displayed.frontend.windowGeometry.value(classic::gui::GuiWindow::Main);
    QVERIFY(geometry.maximized);
    QCOMPARE(geometry.width, 1440);
    QCOMPARE(geometry.height, 900);
    QCOMPARE(displayed.revision, classic::gui::GuiUserSettings::open(root.path()).revision);
}

void GuiUserSettingsTests::open_projects_fallout4_and_vr_formid_databases_without_mutating_file()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    const QString settingsPath = root.filePath(QStringLiteral("CLASSIC Settings.yaml"));

    const QByteArray canonical = QByteArrayLiteral("schema_version: \"1.0\"\n"
                                                   "CLASSIC_Settings:\n"
                                                   "  Managed Game: Fallout 4\n"
                                                   "  Update Check: true\n"
                                                   "  Game Version: auto\n"
                                                   "  FormID Databases:\n"
                                                   "    Fallout4:\n"
                                                   "      - databases/Fallout4 FormIDs.db\n");
    writeSettings(root.path(), canonical);
    const auto canonicalSnapshot = classic::gui::GuiUserSettings::open(root.path());

    QCOMPARE(canonicalSnapshot.classification, QStringLiteral("current"));
    QVERIFY(canonicalSnapshot.update.updateCheck);
    QCOMPARE(canonicalSnapshot.gameSetup.managedGame, QStringLiteral("Fallout4"));
    QCOMPARE(canonicalSnapshot.scan.gameVersion, QStringLiteral("auto"));
    QCOMPARE(canonicalSnapshot.scan.scanFormIdDatabases.value(QStringLiteral("Fallout4")),
             QStringList{QStringLiteral("databases/Fallout4 FormIDs.db")});
    {
        QFile persisted(settingsPath);
        QVERIFY(persisted.open(QIODevice::ReadOnly));
        QCOMPARE(persisted.readAll(), canonical);
    }

    const QByteArray vrSettings = QByteArrayLiteral("schema_version: \"1.0\"\n"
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
    writeSettings(root.path(), vrSettings);
    const auto vrSnapshot = classic::gui::GuiUserSettings::open(root.path());

    QCOMPARE(vrSnapshot.classification, QStringLiteral("current"));
    QCOMPARE(vrSnapshot.gameSetup.managedGame, QStringLiteral("Fallout4VR"));
    QCOMPARE(vrSnapshot.scan.scanFormIdDatabases.value(vrSnapshot.gameSetup.managedGame),
             QStringList({QStringLiteral("databases/Fallout4 FormIDs.db"),
                          QStringLiteral("databases/Shared Extra FormIDs.db"),
                          QStringLiteral("databases/Legacy VR FormIDs.db")}));
    {
        QFile persisted(settingsPath);
        QVERIFY(persisted.open(QIODevice::ReadOnly));
        QCOMPARE(persisted.readAll(), vrSettings);
    }
}

void GuiUserSettingsTests::missing_open_does_not_create_file_and_commit_missing_bootstraps_or_conflicts()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    const QString settingsPath = root.filePath(QStringLiteral("CLASSIC Settings.yaml"));

    const auto missing = classic::gui::GuiUserSettings::open(root.path());
    QCOMPARE(missing.classification, QStringLiteral("missing"));
    QCOMPARE(missing.revision, QStringLiteral("missing"));
    QVERIFY(!QFile::exists(settingsPath));

    classic::gui::GuiUserSettingsChanges changes;
    changes.fcxMode = true;
    changes.autoSwitchAfterScan = false;
    const auto committed = classic::gui::GuiUserSettings::commit(root.path(), QStringLiteral("missing"), changes);

    QCOMPARE(committed.status, QStringLiteral("committed"));
    QVERIFY(QFile::exists(settingsPath));

    const auto reopened = classic::gui::GuiUserSettings::open(root.path());
    QCOMPARE(reopened.classification, QStringLiteral("current"));
    QVERIFY(reopened.scan.fcxMode);
    QVERIFY(!reopened.frontend.autoSwitchAfterScan);

    // Committing with "missing" against an already-existing document returns conflict without overwriting it.
    classic::gui::GuiUserSettingsChanges conflicting;
    conflicting.fcxMode = false;
    const auto second = classic::gui::GuiUserSettings::commit(root.path(), QStringLiteral("missing"), conflicting);
    QCOMPARE(second.status, QStringLiteral("conflict"));
    QCOMPARE(second.expectedRevision, QStringLiteral("missing"));
    QCOMPARE(second.actualRevision, reopened.revision);
    QVERIFY(classic::gui::GuiUserSettings::open(root.path()).scan.fcxMode);

    // Deleting the document after opening also returns conflict with actualRevision == "missing".
    QVERIFY(QFile::remove(settingsPath));
    const auto deletedConflict = classic::gui::GuiUserSettings::commit(root.path(), reopened.revision, conflicting);
    QCOMPARE(deletedConflict.status, QStringLiteral("conflict"));
    QCOMPARE(deletedConflict.expectedRevision, reopened.revision);
    QCOMPARE(deletedConflict.actualRevision, QStringLiteral("missing"));
    QVERIFY(!QFile::exists(settingsPath));
}

void GuiUserSettingsTests::open_projects_every_saved_setup_path()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    writeSettings(root.path(),
                  QByteArrayLiteral("schema_version: \"1.0\"\n"
                                    "CLASSIC_Settings:\n"
                                    "  Managed Game: Fallout 4\n"
                                    "  Game Version: NextGen\n"
                                    "  Game Folder Path: 'D:/Games/Fallout 4'\n"
                                    "  Game EXE Path: 'D:/Games/Fallout 4/Fallout4.exe'\n"
                                    "  Documents Folder Path: 'D:/Documents/My Games/Fallout4'\n"
                                    "  INI Folder Path: 'D:/Documents/My Games/Fallout4'\n"
                                    "  MODS Folder Path: 'D:/Mod Organizer 2/mods'\n"
                                    "  SCAN Custom Path: 'D:/CLASSIC/Crash Logs'\n"
                                    "  Papyrus Log Path: 'D:/Documents/My Games/Fallout4/Logs/Script/Papyrus.0.log'\n"));

    const auto snapshot = classic::gui::GuiUserSettings::open(root.path());

    QCOMPARE(snapshot.gameSetup.managedGame, QStringLiteral("Fallout4"));
    QCOMPARE(snapshot.scan.gameVersion, QStringLiteral("NextGen"));
    QCOMPARE(snapshot.gameSetup.gameRoot.value(), QStringLiteral("D:/Games/Fallout 4"));
    QCOMPARE(snapshot.gameSetup.gameExecutable.value(), QStringLiteral("D:/Games/Fallout 4/Fallout4.exe"));
    QCOMPARE(snapshot.gameSetup.documentsRoot.value(), QStringLiteral("D:/Documents/My Games/Fallout4"));
    QCOMPARE(snapshot.gameSetup.modsRoot.value(), QStringLiteral("D:/Mod Organizer 2/mods"));
    QCOMPARE(snapshot.scan.customScanInput.value(), QStringLiteral("D:/CLASSIC/Crash Logs"));
    QCOMPARE(snapshot.gameSetup.resolvedPapyrusLog.value(),
             QStringLiteral("D:/Documents/My Games/Fallout4/Logs/Script/Papyrus.0.log"));
    QVERIFY(snapshot.diagnostics.empty());
}

void GuiUserSettingsTests::open_projects_resolved_papyrus_log_override_fallback_and_absent()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());

    const auto emptyDefaults = classic::gui::GuiUserSettings::open(root.path());
    QVERIFY(!emptyDefaults.gameSetup.resolvedPapyrusLog.has_value());

    writeSettings(root.path(),
                  QByteArrayLiteral("schema_version: \"1.0\"\n"
                                    "CLASSIC_Settings:\n"
                                    "  Documents Folder Path: 'D:/Documents/My Games/Fallout4'\n"));
    const auto fallback = classic::gui::GuiUserSettings::open(root.path());
    QVERIFY(fallback.gameSetup.resolvedPapyrusLog.has_value());
    QCOMPARE(QDir::fromNativeSeparators(fallback.gameSetup.resolvedPapyrusLog.value()),
             QStringLiteral("D:/Documents/My Games/Fallout4/Logs/Script/Papyrus.0.log"));

    writeSettings(root.path(),
                  QByteArrayLiteral("schema_version: \"1.0\"\n"
                                    "CLASSIC_Settings:\n"
                                    "  Documents Folder Path: 'D:/Documents/My Games/Fallout4'\n"
                                    "  Papyrus Log Path: 'E:/Overrides/Papyrus.0.log'\n"));
    const auto explicitOverride = classic::gui::GuiUserSettings::open(root.path());
    QCOMPARE(explicitOverride.gameSetup.resolvedPapyrusLog.value(), QStringLiteral("E:/Overrides/Papyrus.0.log"));
}

void GuiUserSettingsTests::accepted_paths_commit_as_one_user_settings_update()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    writeSettings(root.path(), completeSettings());
    const auto before = classic::gui::GuiUserSettings::open(root.path());

    classic::gui::GuiUserSettingsChanges accepted;
    accepted.gameRoot = {true, QStringLiteral("E:/Games/Fallout 4 VR")};
    accepted.gameExecutable = {true, QStringLiteral("E:/Games/Fallout 4 VR/Fallout4VR.exe")};
    accepted.documentsRoot = {true, QStringLiteral("E:/Documents/My Games/Fallout4VR")};
    accepted.iniFolder = {true, QStringLiteral("E:/Documents/My Games/Fallout4VR")};
    accepted.modsRoot = {true, QStringLiteral("E:/Mod Organizer 2/mods")};
    accepted.customScanInput = {true, QStringLiteral("E:/CLASSIC/Crash Logs")};

    const auto outcome = classic::gui::GuiUserSettings::commit(root.path(), before.revision, accepted);
    QCOMPARE(outcome.status, QStringLiteral("committed"));

    const auto after = classic::gui::GuiUserSettings::open(root.path());
    QCOMPARE(after.gameSetup.gameRoot.value(), QStringLiteral("E:/Games/Fallout 4 VR"));
    QCOMPARE(after.gameSetup.gameExecutable.value(), QStringLiteral("E:/Games/Fallout 4 VR/Fallout4VR.exe"));
    QCOMPARE(after.gameSetup.documentsRoot.value(), QStringLiteral("E:/Documents/My Games/Fallout4VR"));
    QCOMPARE(after.gameSetup.modsRoot.value(), QStringLiteral("E:/Mod Organizer 2/mods"));
    QCOMPARE(after.scan.customScanInput.value(), QStringLiteral("E:/CLASSIC/Crash Logs"));
    QCOMPARE(QDir::fromNativeSeparators(after.gameSetup.resolvedPapyrusLog.value()),
             QStringLiteral("E:/Documents/My Games/Fallout4VR/Logs/Script/Papyrus.0.log"));

    QFile persisted(root.filePath(QStringLiteral("CLASSIC Settings.yaml")));
    QVERIFY(persisted.open(QIODevice::ReadOnly));
    const QString yaml = QString::fromUtf8(persisted.readAll());
    bool foundIniFolder = false;
    for (const QString& line : yaml.split(QLatin1Char('\n'))) {
        if (line.trimmed().startsWith(QStringLiteral("INI Folder Path:")) &&
            line.contains(QStringLiteral("E:/Documents/My Games/Fallout4VR"))) {
            foundIniFolder = true;
            break;
        }
    }
    QVERIFY2(foundIniFolder, qPrintable(QStringLiteral("Expected persisted INI Folder Path in YAML:\n") + yaml));
}

void GuiUserSettingsTests::one_remembered_path_action_preserves_the_other_displayed_path()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    writeSettings(root.path(), completeSettings());
    const auto displayed = classic::gui::GuiUserSettings::open(root.path());

    classic::gui::GuiUserSettingsChanges stagingAction;
    stagingAction.modsRoot = {true, QStringLiteral("E:/Updated Mods")};
    const auto outcome = classic::gui::GuiUserSettings::commit(root.path(), displayed.revision, stagingAction);

    QCOMPARE(outcome.status, QStringLiteral("committed"));
    const auto current = classic::gui::GuiUserSettings::open(root.path());
    QCOMPARE(current.gameSetup.modsRoot.value(), QStringLiteral("E:/Updated Mods"));
    QCOMPARE(current.scan.customScanInput, displayed.scan.customScanInput);
}

void GuiUserSettingsTests::rejected_path_update_preserves_its_field_diagnostic()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    writeSettings(root.path(), completeSettings());
    const auto snapshot = classic::gui::GuiUserSettings::open(root.path());
    classic::gui::GuiUserSettingsChanges invalid;
    invalid.gameRoot = {true, QStringLiteral("relative/game")};

    const auto outcome = classic::gui::GuiUserSettings::commit(root.path(), snapshot.revision, invalid);

    QCOMPARE(outcome.status, QStringLiteral("rejected"));
    QVERIFY(!outcome.diagnostics.empty());
    QCOMPARE(outcome.diagnostics.front().code, QStringLiteral("invalid_path_game_root"));
    QVERIFY(!outcome.diagnostics.front().message.isEmpty());
}

void GuiUserSettingsTests::malformed_settings_expose_degraded_diagnostics_without_writing()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    const QByteArray malformed = QByteArrayLiteral("CLASSIC_Settings: [\n");
    writeSettings(root.path(), malformed);

    const auto snapshot = classic::gui::GuiUserSettings::open(root.path());

    QCOMPARE(snapshot.classification, QStringLiteral("malformed"));
    QCOMPARE(snapshot.commitEligibility, QStringLiteral("blocked_untrusted"));
    QVERIFY(!snapshot.diagnostics.empty());
    QFile persisted(root.filePath(QStringLiteral("CLASSIC Settings.yaml")));
    QVERIFY(persisted.open(QIODevice::ReadOnly));
    QCOMPARE(persisted.readAll(), malformed);
}

void GuiUserSettingsTests::commit_and_geometry_transition_preserve_top_level_unknowns_and_refresh_revision()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    const QString settingsPath = root.filePath(QStringLiteral("CLASSIC Settings.yaml"));
    writeSettings(root.path(), QByteArrayLiteral("schema_version: \"1.0\"\n"
                                                 "CLASSIC_Settings:\n"
                                                 "  Update Check: true\n"
                                                 "UI:\n"
                                                 "  window_geometry:\n"
                                                 "    main_tab:\n"
                                                 "      maximized: false\n"
                                                 "      width: 640\n"
                                                 "      height: 500\n"
                                                 "ThirdPartyPlugin:\n"
                                                 "  enabled: true\n"
                                                 "  retry_count: 3\n"));

    const auto initial = classic::gui::GuiUserSettings::open(root.path());
    classic::gui::GuiUserSettingsChanges changes;
    changes.updateCheck = false;
    const auto committed = classic::gui::GuiUserSettings::commit(root.path(), initial.revision, changes);
    QCOMPARE(committed.status, QStringLiteral("committed"));

    changes.updateCheck = true;
    const auto stale = classic::gui::GuiUserSettings::commit(root.path(), initial.revision, changes);
    QCOMPARE(stale.status, QStringLiteral("conflict"));

    auto snapshot = classic::gui::GuiUserSettings::open(root.path());
    const QString afterCommitRevision = snapshot.revision;
    QVERIFY(afterCommitRevision.startsWith(QStringLiteral("sha256:")));
    QVERIFY(afterCommitRevision != initial.revision);
    const auto geometry = classic::gui::GuiUserSettings::commitFrontendTransition(
        root.path(), snapshot,
        classic::gui::GuiWindowGeometryChange{classic::gui::GuiWindow::Main, {false, 940, 710}});
    QCOMPARE(geometry.status, QStringLiteral("committed"));

    const auto reopened = classic::gui::GuiUserSettings::open(root.path());
    QVERIFY(!reopened.update.updateCheck);
    const auto window = reopened.frontend.windowGeometry.value(classic::gui::GuiWindow::Main);
    QCOMPARE(window.width, 940);
    QCOMPARE(window.height, 710);
    QVERIFY(!window.maximized);
    QCOMPARE(snapshot.revision, reopened.revision);
    QVERIFY(snapshot.revision != afterCommitRevision);

    // A subsequent interactive commit using the refreshed snapshot revision succeeds without conflict.
    classic::gui::GuiUserSettingsChanges followUp;
    followUp.updateCheck = true;
    const auto followUpOutcome = classic::gui::GuiUserSettings::commit(root.path(), snapshot.revision, followUp);
    QCOMPARE(followUpOutcome.status, QStringLiteral("committed"));
    QVERIFY(classic::gui::GuiUserSettings::open(root.path()).update.updateCheck);

    QFile persisted(settingsPath);
    QVERIFY(persisted.open(QIODevice::ReadOnly));
    const QByteArray bytes = persisted.readAll();
    QVERIFY(bytes.contains("ThirdPartyPlugin:"));
    QVERIFY(bytes.contains("retry_count: 3"));
}

void GuiUserSettingsTests::prepare_interactive_startup_silently_bootstraps_fresh_root_once()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    const QString settingsPath = root.filePath(QStringLiteral("CLASSIC Settings.yaml"));

    const auto first = classic::gui::GuiUserSettings::prepareInteractiveStartup(root.path());

    QCOMPARE(first.logEntries.size(), std::size_t{1});
    QCOMPARE(first.logEntries.front().level, QStringLiteral("info"));
    QCOMPARE(first.logEntries.front().message,
             QStringLiteral("Silent Startup Bootstrap created canonical CLASSIC Settings.yaml"));
    QVERIFY(QFile::exists(settingsPath));
    QVERIFY(!QDir(root.filePath(QStringLiteral("CLASSIC Backup"))).exists());
    QCOMPARE(first.snapshot.classification, QStringLiteral("current"));
    QCOMPARE(first.snapshot.commitEligibility, QStringLiteral("eligible"));
    QVERIFY(first.snapshot.revision.startsWith(QStringLiteral("sha256:")));
    QVERIFY(first.snapshot.diagnostics.empty());

    const auto second = classic::gui::GuiUserSettings::prepareInteractiveStartup(root.path());
    QVERIFY(second.logEntries.empty());
    QCOMPARE(second.snapshot.revision, first.snapshot.revision);
}

void GuiUserSettingsTests::prepare_interactive_startup_migrates_legacy_before_bootstrap()
{
    // Legacy-location canonical YAML under CLASSIC Data/CLASSIC Settings.yaml.
    {
        QTemporaryDir root;
        QVERIFY(root.isValid());
        QVERIFY(QDir(root.path()).mkpath(QStringLiteral("CLASSIC Data")));
        const QString legacyPath = root.filePath(QStringLiteral("CLASSIC Data/CLASSIC Settings.yaml"));
        const QByteArray legacyContent = completeSettings();
        {
            QFile file(legacyPath);
            QVERIFY(file.open(QIODevice::WriteOnly | QIODevice::Truncate));
            QCOMPARE(file.write(legacyContent), legacyContent.size());
        }

        const auto outcome = classic::gui::GuiUserSettings::prepareInteractiveStartup(root.path());

        QCOMPARE(outcome.logEntries.size(), std::size_t{1});
        QCOMPARE(outcome.logEntries.front().level, QStringLiteral("info"));
        QCOMPARE(outcome.logEntries.front().message,
                 QStringLiteral("Silent Startup Migration migrated User Settings to canonical layout"));
        QCOMPARE(outcome.snapshot.classification, QStringLiteral("current"));
        QCOMPARE(outcome.snapshot.commitEligibility, QStringLiteral("eligible"));
        QVERIFY(outcome.snapshot.revision.startsWith(QStringLiteral("sha256:")));
        const QStringList backups = migrationBackupFiles(root.path());
        QCOMPARE(backups.size(), 1);
        QFile backup(backups.front());
        QVERIFY(backup.open(QIODevice::ReadOnly));
        QCOMPARE(backup.readAll(), legacyContent);
    }

    // Legacy-flat ClassicConfig YAML at CLASSIC Settings.yaml.
    {
        QTemporaryDir root;
        QVERIFY(root.isValid());
        const QByteArray flatContent = QByteArrayLiteral("update_check: false\n"
                                                         "fcx_mode: true\n"
                                                         "simplify_logs: true\n");
        writeSettings(root.path(), flatContent);

        const auto outcome = classic::gui::GuiUserSettings::prepareInteractiveStartup(root.path());

        QCOMPARE(outcome.logEntries.size(), std::size_t{1});
        QCOMPARE(outcome.logEntries.front().level, QStringLiteral("info"));
        QCOMPARE(outcome.logEntries.front().message,
                 QStringLiteral("Silent Startup Migration migrated User Settings to canonical layout"));
        QCOMPARE(outcome.snapshot.classification, QStringLiteral("current"));
        QCOMPARE(outcome.snapshot.commitEligibility, QStringLiteral("eligible"));
        QVERIFY(!outcome.snapshot.update.updateCheck);
        QVERIFY(outcome.snapshot.scan.fcxMode);
        QVERIFY(outcome.snapshot.scan.simplifyLogs);
        const QStringList backups = migrationBackupFiles(root.path());
        QCOMPARE(backups.size(), 1);
        QFile backup(backups.front());
        QVERIFY(backup.open(QIODevice::ReadOnly));
        QCOMPARE(backup.readAll(), flatContent);
    }
}

void GuiUserSettingsTests::prepare_interactive_startup_leaves_degraded_documents_untouched_with_diagnostics()
{
    struct DegradedCase {
        QByteArray content;
        QString expectedClassification;
    };
    const std::vector<DegradedCase> cases{
        {QByteArrayLiteral("schema_version: [malformed\n"), QStringLiteral("malformed")},
        {QByteArrayLiteral("schema_version: \"2.0\"\nCLASSIC_Settings:\n  Update Check: true\n"),
         QStringLiteral("future_major")},
    };

    for (const auto& testCase : cases) {
        QTemporaryDir root;
        QVERIFY(root.isValid());
        writeSettings(root.path(), testCase.content);
        const QString settingsPath = root.filePath(QStringLiteral("CLASSIC Settings.yaml"));

        const auto outcome = classic::gui::GuiUserSettings::prepareInteractiveStartup(root.path());

        QVERIFY(outcome.logEntries.empty());
        QCOMPARE(outcome.snapshot.classification, testCase.expectedClassification);
        QCOMPARE(outcome.snapshot.commitEligibility, QStringLiteral("blocked_untrusted"));
        QVERIFY(!outcome.snapshot.diagnostics.empty());

        QFile persisted(settingsPath);
        QVERIFY(persisted.open(QIODevice::ReadOnly));
        QCOMPARE(persisted.readAll(), testCase.content);
    }
}

void GuiUserSettingsTests::
    prepare_interactive_startup_reports_failed_bootstrap_with_published_defaults_on_unwritable_root()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    const QString nonexistent = root.filePath(QStringLiteral("unwritable-missing-root"));

    const auto outcome = classic::gui::GuiUserSettings::prepareInteractiveStartup(nonexistent);

    QCOMPARE(outcome.logEntries.size(), std::size_t{1});
    QCOMPARE(outcome.logEntries.front().level, QStringLiteral("warning"));
    QVERIFY(outcome.logEntries.front().message.startsWith(QStringLiteral("User Settings bootstrap failed [")));
    QVERIFY(!QDir(nonexistent).exists());

    const auto defaults = classic::gui::GuiUserSettings::publishedDefaults();
    QCOMPARE(outcome.snapshot.classification, QStringLiteral("missing"));
    QCOMPARE(outcome.snapshot.revision, QStringLiteral("missing"));
    QCOMPARE(outcome.snapshot.update.updateCheck, defaults.update.updateCheck);
    QCOMPARE(outcome.snapshot.frontend.autoSwitchAfterScan, defaults.frontend.autoSwitchAfterScan);
}

void GuiUserSettingsTests::validation_metadata_and_absolute_path_delegate_to_core_rules()
{
    const auto metadata = classic::gui::GuiUserSettings::validationMetadata();
    QCOMPARE(metadata.maxConcurrentScansMax, 32);

    QStringList gameVersionTokens;
    QStringList gameVersionLabels;
    for (const auto& option : metadata.gameVersionOptions) {
        gameVersionTokens.append(option.token);
        gameVersionLabels.append(option.label);
    }
    QCOMPARE(gameVersionTokens, QStringList({QStringLiteral("auto"), QStringLiteral("Original"),
                                             QStringLiteral("NextGen"), QStringLiteral("AnniversaryEdition"),
                                             QStringLiteral("VR")}));
    QCOMPARE(gameVersionLabels, QStringList({QStringLiteral("Auto"), QStringLiteral("Original"),
                                             QStringLiteral("NextGen"), QStringLiteral("AnniversaryEdition"),
                                             QStringLiteral("VR")}));

    QStringList updateSourceTokens;
    QStringList updateSourceLabels;
    for (const auto& option : metadata.updateSourceOptions) {
        updateSourceTokens.append(option.token);
        updateSourceLabels.append(option.label);
    }
    QCOMPARE(updateSourceTokens, QStringList({QStringLiteral("GitHub"), QStringLiteral("Both")}));
    QCOMPARE(updateSourceLabels, QStringList({QStringLiteral("GitHub"), QStringLiteral("Both")}));

    QVERIFY(classic::gui::GuiUserSettings::isAbsoluteUserPath(
        QStringLiteral("/home/deck/.local/share/Steam/steamapps/compatdata/377160/pfx/drive_c/Unsolved")));
    QVERIFY(classic::gui::GuiUserSettings::isAbsoluteUserPath(QStringLiteral("C:/CLASSIC/Unsolved")));
    QVERIFY(classic::gui::GuiUserSettings::isAbsoluteUserPath(QStringLiteral("D:\\CLASSIC\\Unsolved")));
    QVERIFY(classic::gui::GuiUserSettings::isAbsoluteUserPath(QStringLiteral("\\\\fileserver\\share\\Unsolved")));
    QVERIFY(classic::gui::GuiUserSettings::isAbsoluteUserPath(QStringLiteral("//fileserver/share/Unsolved")));
    QVERIFY(!classic::gui::GuiUserSettings::isAbsoluteUserPath(QString()));
    QVERIFY(!classic::gui::GuiUserSettings::isAbsoluteUserPath(QStringLiteral("relative/unsolved")));
    QVERIFY(!classic::gui::GuiUserSettings::isAbsoluteUserPath(QStringLiteral("C:relative/unsolved")));
    QVERIFY(!classic::gui::GuiUserSettings::isAbsoluteUserPath(QStringLiteral("\\single-backslash")));
}

namespace {

/// Creates a QTemporaryDir outside Windows %TEMP% (AppData\Local\Temp) so
/// core restricted-system-path checks treat fixture directories as valid game/docs folders.
QString makeNonRestrictedTempBase()
{
    const QString base = QDir::cleanPath(QStringLiteral(QT_TESTCASE_SOURCEDIR "/../../target/tmp-gui-intake-tests"));
    QDir().mkpath(base);
    return base;
}

class TestableGameSetupIntakeDialog final : public GameSetupIntakeDialog {
public:
    explicit TestableGameSetupIntakeDialog(const classic::scangame::FirstRunGameSetupIntakePlanDto& plan)
        : GameSetupIntakeDialog(plan, nullptr)
    {
    }

    QString nextSelectedFolder;

protected:
    QString selectFolder(const QString& /*caption*/, const QString& /*currentDir*/) override
    {
        return nextSelectedFolder;
    }
};

} // namespace

void GuiUserSettingsTests::first_run_intake_planner_skips_non_eligible_settings_read_only()
{
    const QString base = makeNonRestrictedTempBase();

    // BlockedUntrusted (malformed YAML) -> should_prompt == false, untouched bytes.
    QTemporaryDir malformedRoot(base + QStringLiteral("/malformed-XXXXXX"));
    QVERIFY(malformedRoot.isValid());
    const QByteArray malformedBytes = QByteArrayLiteral("CLASSIC_Settings: [\n");
    writeSettings(malformedRoot.path(), malformedBytes);

    const auto malformedPlan =
        classic::scangame::plan_first_run_game_setup_intake(classic::toRustString(malformedRoot.path()));
    QVERIFY(!malformedPlan.should_prompt);
    QVERIFY(malformedPlan.base_revision.empty());
    {
        QFile file(malformedRoot.filePath(QStringLiteral("CLASSIC Settings.yaml")));
        QVERIFY(file.open(QIODevice::ReadOnly));
        QCOMPARE(file.readAll(), malformedBytes);
    }

    // RequiresMigration (legacy unversioned YAML) -> should_prompt == false, untouched bytes.
    QTemporaryDir legacyRoot(base + QStringLiteral("/legacy-XXXXXX"));
    QVERIFY(legacyRoot.isValid());
    const QByteArray legacyBytes = QByteArrayLiteral("CLASSIC_Settings:\n  Managed Game: Fallout4\n");
    writeSettings(legacyRoot.path(), legacyBytes);

    const auto legacyPlan =
        classic::scangame::plan_first_run_game_setup_intake(classic::toRustString(legacyRoot.path()));
    QVERIFY(!legacyPlan.should_prompt);
    QVERIFY(legacyPlan.base_revision.empty());
    {
        QFile file(legacyRoot.filePath(QStringLiteral("CLASSIC Settings.yaml")));
        QVERIFY(file.open(QIODevice::ReadOnly));
        QCOMPARE(file.readAll(), legacyBytes);
    }
}

void GuiUserSettingsTests::unified_game_setup_intake_dialog_validates_live_and_commits_with_saved_exe()
{
    const QString base = makeNonRestrictedTempBase();
    QTemporaryDir root(base + QStringLiteral("/intake-XXXXXX"));
    QVERIFY(root.isValid());

    const QString gameDir = root.filePath(QStringLiteral("Fallout4"));
    const QString docsDir = root.filePath(QStringLiteral("MyGamesFallout4"));
    const QString restrictedDocs = root.filePath(QStringLiteral("AppData/Fallout4"));
    QVERIFY(QDir().mkpath(gameDir));
    QVERIFY(QDir().mkpath(docsDir));
    QVERIFY(QDir().mkpath(restrictedDocs));

    // Seed a custom saved Game EXE Path inside gameDir, omit Game Folder Path (so core proposes
    // gameDir from the saved exe), and point Documents Folder Path at an existing restricted dir
    // (deterministic on any host without triggering host DocsPathFinder auto-detection, while
    // failing initial_validation so Save starts disabled).
    const QString customExe = gameDir + QStringLiteral("/Fallout4Custom.exe");
    {
        QFile exe(customExe);
        QVERIFY(exe.open(QIODevice::WriteOnly));
        exe.write("stub");
    }
    const QByteArray initialYaml =
        QStringLiteral("schema_version: \"1.0\"\n"
                       "CLASSIC_Settings:\n"
                       "  Managed Game: Fallout4\n"
                       "  Game Version: Original\n"
                       "  Game EXE Path: '%1'\n"
                       "  Documents Folder Path: '%2'\n")
            .arg(customExe, restrictedDocs)
            .toUtf8();
    writeSettings(root.path(), initialYaml);

    const auto plan = classic::scangame::plan_first_run_game_setup_intake(classic::toRustString(root.path()));
    QVERIFY(plan.should_prompt);
    QVERIFY(!plan.base_revision.empty());
    QCOMPARE(classic::toQString(plan.managed_game), QStringLiteral("Fallout4"));
    QCOMPARE(classic::toQString(plan.game_display_name), QStringLiteral("Fallout 4"));
    QCOMPARE(classic::toQString(plan.selected_game_version), QStringLiteral("Original"));
    QCOMPARE(QDir::cleanPath(classic::toQString(plan.existing_game_executable)), QDir::cleanPath(customExe));
    QCOMPARE(classic::toQString(plan.xse_name), QStringLiteral("F4SE"));
    QCOMPARE(classic::toQString(plan.xse_loader_name), QStringLiteral("f4se_loader.exe"));
    QVERIFY(!plan.xse_loader_found);
    QVERIFY(plan.game_root_proposed);
    QVERIFY(!plan.docs_root_proposed);
    QVERIFY(plan.game_root_error.empty());
    QVERIFY(classic::toQString(plan.docs_root_error).contains(QStringLiteral("restricted")));

    // Planning must stay strictly read-only.
    {
        QFile file(root.filePath(QStringLiteral("CLASSIC Settings.yaml")));
        QVERIFY(file.open(QIODevice::ReadOnly));
        QCOMPARE(file.readAll(), initialYaml);
    }

    // Skip for Now rejects non-destructively without touching User Settings.
    {
        TestableGameSetupIntakeDialog skipDialog(plan);
        auto* skipBtn = skipDialog.findChild<QPushButton*>(QStringLiteral("skipButton"));
        QVERIFY(skipBtn);
        QTest::mouseClick(skipBtn, Qt::LeftButton);
        QCOMPARE(skipDialog.result(), static_cast<int>(QDialog::Rejected));
        QFile file(root.filePath(QStringLiteral("CLASSIC Settings.yaml")));
        QVERIFY(file.open(QIODevice::ReadOnly));
        QCOMPARE(file.readAll(), initialYaml);
    }

    TestableGameSetupIntakeDialog dialog(plan);

    // Human-facing labels only: no raw Vocabulary Tokens anywhere in dialog labels.
    bool sawGameFolderLabel = false;
    bool sawDocsFolderLabel = false;
    for (const auto* label : dialog.findChildren<QLabel*>()) {
        const QString text = label->text();
        QVERIFY2(!text.contains(QStringLiteral("game_root")), qPrintable(text));
        QVERIFY2(!text.contains(QStringLiteral("docs_root")), qPrintable(text));
        if (text == QStringLiteral("Game Folder")) {
            sawGameFolderLabel = true;
        }
        if (text == QStringLiteral("Documents Folder")) {
            sawDocsFolderLabel = true;
        }
    }
    QVERIFY(sawGameFolderLabel);
    QVERIFY(sawDocsFolderLabel);

    auto* gameBadge = dialog.findChild<QLabel*>(QStringLiteral("gameDetectedBadge"));
    auto* docsBadge = dialog.findChild<QLabel*>(QStringLiteral("docsDetectedBadge"));
    auto* gameEdit = dialog.findChild<QLineEdit*>(QStringLiteral("gameFolderEdit"));
    auto* docsEdit = dialog.findChild<QLineEdit*>(QStringLiteral("docsFolderEdit"));
    auto* gameErr = dialog.findChild<QLabel*>(QStringLiteral("gameFolderError"));
    auto* docsErr = dialog.findChild<QLabel*>(QStringLiteral("docsFolderError"));
    auto* xseStatus = dialog.findChild<QLabel*>(QStringLiteral("xseLoaderStatus"));
    auto* browseDocsBtn = dialog.findChild<QPushButton*>(QStringLiteral("browseDocsButton"));
    auto* saveBtn = dialog.findChild<QPushButton*>(QStringLiteral("saveButton"));
    QVERIFY(gameBadge && docsBadge && gameEdit && docsEdit && gameErr && docsErr && xseStatus && browseDocsBtn &&
            saveBtn);

    // Initial state: Game Detected badge shown, Docs badge hidden, Save disabled until both valid.
    QVERIFY(!gameBadge->isHidden());
    QVERIFY(docsBadge->isHidden());
    QVERIFY(gameErr->isHidden());
    QVERIFY(!docsErr->isHidden());
    QVERIFY(docsErr->text().contains(QStringLiteral("restricted")));
    QVERIFY(!dialog.canSave());
    QVERIFY(!saveBtn->isEnabled());
    QCOMPARE(xseStatus->text(), QStringLiteral("Expected XSE loader: f4se_loader.exe (F4SE)"));

    // Live validation: non-existent Docs folder stays rejected and keeps Save disabled.
    docsEdit->setText(root.filePath(QStringLiteral("MissingDocs")));
    QVERIFY(!docsErr->isHidden());
    QVERIFY(!dialog.canSave());
    QVERIFY(!saveBtn->isEnabled());

    // Place f4se_loader.exe inside gameDir and re-trigger edit -> live XSE status updates to found,
    // and editing Game Folder clears its Detected badge.
    {
        QFile loader(gameDir + QStringLiteral("/f4se_loader.exe"));
        QVERIFY(loader.open(QIODevice::WriteOnly));
        loader.write("stub");
    }
    gameEdit->setText(gameDir + QStringLiteral(" "));
    QVERIFY(gameBadge->isHidden());
    QCOMPARE(xseStatus->text(),
             QStringLiteral("Expected XSE loader: f4se_loader.exe (F4SE) — found in selected folder"));
    QVERIFY(!dialog.canSave()); // Docs is still missing.

    // Browse seam selects valid Docs folder -> inline error clears and Save becomes enabled.
    dialog.nextSelectedFolder = docsDir;
    QTest::mouseClick(browseDocsBtn, Qt::LeftButton);
    QVERIFY(docsErr->isHidden());
    QVERIFY(dialog.canSave());
    QVERIFY(saveBtn->isEnabled());

    // Clicking Save Setup Paths accepts the dialog.
    QTest::mouseClick(saveBtn, Qt::LeftButton);
    QCOMPARE(dialog.result(), static_cast<int>(QDialog::Accepted));

    // Normalizing against plan.existing_game_executable preserves Fallout4Custom.exe and syncs ini_folder,
    // and committing against plan.base_revision succeeds in one atomic update.
    const auto normalized = classic::scangame::normalize_accepted_game_setup_paths(
        plan.managed_game, plan.selected_game_version, classic::toRustString(dialog.gamePath()),
        classic::toRustString(dialog.docsPath()), plan.existing_game_executable);
    QCOMPARE(QDir::cleanPath(classic::toQString(normalized.game_executable)), QDir::cleanPath(customExe));
    QCOMPARE(QDir::cleanPath(classic::toQString(normalized.documents_root)), QDir::cleanPath(docsDir));
    QCOMPARE(QDir::cleanPath(classic::toQString(normalized.ini_folder)), QDir::cleanPath(docsDir));

    classic::gui::GuiUserSettingsChanges changes;
    changes.gameRoot = {true, classic::toQString(normalized.game_root)};
    changes.gameExecutable = {true, classic::toQString(normalized.game_executable)};
    changes.documentsRoot = {true, classic::toQString(normalized.documents_root)};
    changes.iniFolder = {true, classic::toQString(normalized.ini_folder)};

    const auto committed =
        classic::gui::GuiUserSettings::commit(root.path(), classic::toQString(plan.base_revision), changes);
    QCOMPARE(committed.status, QStringLiteral("committed"));

    const auto reopened = classic::gui::GuiUserSettings::open(root.path());
    QCOMPARE(QDir::cleanPath(reopened.gameSetup.gameRoot.value_or(QString())), QDir::cleanPath(gameDir));
    QCOMPARE(QDir::cleanPath(reopened.gameSetup.gameExecutable.value_or(QString())), QDir::cleanPath(customExe));
    QCOMPARE(QDir::cleanPath(reopened.gameSetup.documentsRoot.value_or(QString())), QDir::cleanPath(docsDir));

    // After committing valid folders, re-running the planner returns should_prompt == false.
    const auto afterPlan = classic::scangame::plan_first_run_game_setup_intake(classic::toRustString(root.path()));
    QVERIFY(!afterPlan.should_prompt);
}

void GuiUserSettingsTests::mainwindow_startup_seeds_backup_controller_game_root_without_intake_prompt()
{
    const QString base = makeNonRestrictedTempBase();
    QTemporaryDir root(base + QStringLiteral("/mw-backup-XXXXXX"));
    QVERIFY(root.isValid());

    const QString gameDir = root.filePath(QStringLiteral("Starfield"));
    const QString docsDir = root.filePath(QStringLiteral("StarfieldDocs"));
    const QString exePath = gameDir + QStringLiteral("/Starfield.exe");
    QVERIFY(QDir().mkpath(root.filePath(QStringLiteral("CLASSIC Data"))));
    QVERIFY(QDir().mkpath(gameDir));
    QVERIFY(QDir().mkpath(docsDir));
    {
        QFile exe(exePath);
        QVERIFY(exe.open(QIODevice::WriteOnly));
        exe.write("stub");
    }

    const QString loaderPath = gameDir + QStringLiteral("/f4se_loader.exe");
    {
        QFile loader(loaderPath);
        QVERIFY(loader.open(QIODevice::WriteOnly));
        loader.write("loader-stub");
    }

    const QByteArray yaml =
        QStringLiteral("schema_version: \"1.0\"\n"
                       "CLASSIC_Settings:\n"
                       "  Update Check: false\n"
                       "  Managed Game: Starfield\n"
                       "  Game Version: Original\n"
                       "  Game Folder Path: '%1'\n"
                       "  Game EXE Path: '%2'\n"
                       "  Documents Folder Path: '%3'\n")
            .arg(gameDir, exePath, docsDir)
            .toUtf8();
    writeSettings(root.path(), yaml);

    // Confirm first-run intake does not prompt for this fixture.
    const auto plan = classic::scangame::plan_first_run_game_setup_intake(classic::toRustString(root.path()));
    QVERIFY(!plan.should_prompt);

    const QString backupFile = gameDir + QStringLiteral("/CLASSIC_Backups/XSE_Backup/f4se_loader.exe");

    // Full startup (`runStartup = true`): File Backup action targets saved gameRoot from startup snapshot.
    {
        MainWindow window(nullptr, root.path(), /*runStartup=*/true);
        auto* backupController = window.findChild<BackupController*>();
        auto* btnBackupXse = window.findChild<QPushButton*>(QStringLiteral("btnBackup_xse"));
        QVERIFY(backupController && btnBackupXse);

        QSignalSpy completedSpy(backupController, &BackupController::operationCompleted);
        QTest::mouseClick(btnBackupXse, Qt::LeftButton);
        QTRY_COMPARE_WITH_TIMEOUT(completedSpy.count(), 1, 15000);
        QVERIFY(QFile::exists(backupFile));
    }

    QVERIFY(QDir(gameDir + QStringLiteral("/CLASSIC_Backups")).removeRecursively());

    // Without running checkFirstRunPaths (same post-init state as Skip/Cancel): live startup snapshot still targets gameDir.
    {
        MainWindow window(nullptr, root.path(), /*runStartup=*/false);
        auto* backupController = window.findChild<BackupController*>();
        auto* btnBackupXse = window.findChild<QPushButton*>(QStringLiteral("btnBackup_xse"));
        QVERIFY(backupController && btnBackupXse);

        QSignalSpy completedSpy(backupController, &BackupController::operationCompleted);
        QTest::mouseClick(btnBackupXse, Qt::LeftButton);
        QTRY_COMPARE_WITH_TIMEOUT(completedSpy.count(), 1, 15000);
        QVERIFY(QFile::exists(backupFile));
    }
}

void GuiUserSettingsTests::mainwindow_startup_logs_only_warning_startup_entries_via_qwarning()
{
    auto hasStartupWarning = [](const QStringList& warnings, const QString& prefix) {
        for (const QString& line : warnings) {
            if (line.startsWith(prefix)) {
                return true;
            }
        }
        return false;
    };

    // Info-only bootstrap and clean migration stay silent on qWarning.
    {
        QTemporaryDir root;
        QVERIFY(root.isValid());
        ScopedQtWarningCapture capture;
        MainWindow window(nullptr, root.path(), false);
        QVERIFY(!hasStartupWarning(capture.warnings, QStringLiteral("Silent Startup")));
        QVERIFY(!hasStartupWarning(capture.warnings, QStringLiteral("User Settings bootstrap")));
        QVERIFY(!hasStartupWarning(capture.warnings, QStringLiteral("User Settings migration")));
    }
    {
        QTemporaryDir root;
        QVERIFY(root.isValid());
        writeSettings(root.path(), QByteArrayLiteral("fcx_mode: true\nupdate_check: false\n"));
        ScopedQtWarningCapture capture;
        MainWindow window(nullptr, root.path(), false);
        QVERIFY(!hasStartupWarning(capture.warnings, QStringLiteral("Silent Startup")));
        QVERIFY(!hasStartupWarning(capture.warnings, QStringLiteral("User Settings migration")));
    }

    // Failed bootstrap emits the core Warning log entry via qWarning.
    {
        QTemporaryDir root;
        QVERIFY(root.isValid());
        const QString nonexistent = root.filePath(QStringLiteral("missing-startup-root"));
        ScopedQtWarningCapture capture;
        MainWindow window(nullptr, nonexistent, false);
        QVERIFY2(hasStartupWarning(capture.warnings, QStringLiteral("User Settings bootstrap failed [")),
                 qPrintable(QStringLiteral("Expected bootstrap failure qWarning, got: ") +
                            capture.warnings.join(QStringLiteral(" | "))));
    }

    // Failed migration emits the core Warning log entry via qWarning.
    {
        QTemporaryDir root;
        QVERIFY(root.isValid());
        QVERIFY(QDir(root.path()).mkpath(QStringLiteral("CLASSIC Data")));
        {
            QFile legacy(root.filePath(QStringLiteral("CLASSIC Data/CLASSIC Settings.yaml")));
            QVERIFY(legacy.open(QIODevice::WriteOnly | QIODevice::Truncate));
            const QByteArray content = completeSettings();
            QCOMPARE(legacy.write(content), content.size());
        }
        {
            QFile blocker(root.filePath(QStringLiteral("CLASSIC Backup")));
            QVERIFY(blocker.open(QIODevice::WriteOnly | QIODevice::Truncate));
            QVERIFY(blocker.write("blocking file") > 0);
        }
        ScopedQtWarningCapture capture;
        MainWindow window(nullptr, root.path(), false);
        QVERIFY2(hasStartupWarning(capture.warnings, QStringLiteral("User Settings migration failed [")),
                 qPrintable(QStringLiteral("Expected migration failure qWarning, got: ") +
                            capture.warnings.join(QStringLiteral(" | "))));
    }
}

void GuiUserSettingsTests::mainwindow_reload_is_read_only_and_preserves_active_window_geometry()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    QVERIFY(QDir(root.path()).mkpath(QStringLiteral("CLASSIC Data")));

    const QString gameDir = root.filePath(QStringLiteral("GameRoot"));
    const QString stagingDir = root.filePath(QStringLiteral("StagingMods"));
    const QString customDir = root.filePath(QStringLiteral("CustomScan"));
    QVERIFY(QDir().mkpath(gameDir));
    QVERIFY(QDir().mkpath(stagingDir));
    QVERIFY(QDir().mkpath(customDir));
    {
        QFile loader(QDir(gameDir).filePath(QStringLiteral("f4se_loader.exe")));
        QVERIFY(loader.open(QIODevice::WriteOnly | QIODevice::Truncate));
        loader.write("loader-stub");
    }
    {
        QFile report(QDir(customDir).filePath(QStringLiteral("crash-reload-AUTOSCAN.md")));
        QVERIFY(report.open(QIODevice::WriteOnly | QIODevice::Truncate));
        report.write("# Crash Report\n");
    }

    const QString settingsPath = root.filePath(QStringLiteral("CLASSIC Settings.yaml"));
    QVERIFY(!QFile::exists(settingsPath));

    {
        MainWindow window(nullptr, root.path(), /*runStartup=*/false);
        // Startup runs prepareInteractiveStartup once and silently bootstraps the fresh root.
        QVERIFY(QFile::exists(settingsPath));
        QCOMPARE(window.size(), QSize(640, 500));

        QLineEdit* stagingEdit = nullptr;
        QLineEdit* customEdit = nullptr;
        for (auto* edit : window.findChildren<QLineEdit*>()) {
            if (edit->placeholderText().contains(QStringLiteral("staging"), Qt::CaseInsensitive)) {
                stagingEdit = edit;
            } else if (edit->placeholderText().contains(QStringLiteral("custom scan"), Qt::CaseInsensitive)) {
                customEdit = edit;
            }
        }
        auto* backupController = window.findChild<BackupController*>();
        auto* reportListWidget = window.findChild<ReportListWidget*>();
        auto* reportList = reportListWidget ? reportListWidget->findChild<QListWidget*>() : nullptr;
        auto* tabWidget = window.findChild<QTabWidget*>();
        QVERIFY(stagingEdit && customEdit && backupController && reportListWidget && reportList && tabWidget);

        // Resize active window to a distinct unsaved geometry before triggering reload.
        const QSize activeSize(900, 700);
        window.resize(activeSize);
        QCOMPARE(window.size(), activeSize);

        // Update persisted User Settings on disk, keeping disk geometry at 640x500.
        const auto current = classic::gui::GuiUserSettings::open(root.path());
        classic::gui::GuiUserSettingsChanges changes;
        changes.gameRoot = {true, gameDir};
        changes.modsRoot = {true, stagingDir};
        changes.customScanInput = {true, customDir};
        changes.autoSwitchAfterScan = false;
        const auto committed = classic::gui::GuiUserSettings::commit(root.path(), current.revision, changes);
        QCOMPARE(committed.status, QStringLiteral("committed"));

        emit SignalHub::instance().settingsChanged();
        QCoreApplication::processEvents();

        // Reload must preserve active resized geometry while refreshing all downstream consumers.
        QCOMPARE(window.size(), activeSize);
        QCOMPARE(QDir::cleanPath(stagingEdit->text()), QDir::cleanPath(stagingDir));
        QCOMPARE(QDir::cleanPath(customEdit->text()), QDir::cleanPath(customDir));

        auto* btnBackupXse = window.findChild<QPushButton*>(QStringLiteral("btnBackup_xse"));
        auto* btnRemoveXse = window.findChild<QPushButton*>(QStringLiteral("btnRemove_xse"));
        auto* btnOpenBackups = window.findChild<QPushButton*>(QStringLiteral("btnOpenClassicBackups"));
        QVERIFY(btnBackupXse && btnRemoveXse && btnOpenBackups);

        const QString backedUpLoader = QDir(gameDir).filePath(QStringLiteral("CLASSIC_Backups/XSE_Backup/f4se_loader.exe"));
        {
            QSignalSpy completedSpy(backupController, &BackupController::operationCompleted);
            QTest::mouseClick(btnBackupXse, Qt::LeftButton);
            QTRY_COMPARE_WITH_TIMEOUT(completedSpy.count(), 1, 15000);
            QVERIFY(QFile::exists(backedUpLoader));
        }

        bool foundCustomReport = false;
        for (int i = 0; i < reportList->count(); ++i) {
            if (reportList->item(i)->text().contains(QStringLiteral("crash-reload-AUTOSCAN.md"))) {
                foundCustomReport = true;
                break;
            }
        }
        QVERIFY2(foundCustomReport, "reloadSettings() should refresh ResultsController report directories");

        // Confirm autoSwitchAfterScan = false propagated to ResultsController.
        tabWidget->setCurrentIndex(0);
        emit SignalHub::instance().scanCompleted();
        QCoreApplication::processEvents();
        QCOMPARE(tabWidget->currentIndex(), 0);

        // Clearing Game Folder Path and reloading must immediately prevent File Backup actions
        // and OPEN CLASSIC BACKUPS from targeting the previously configured folder.
        const auto afterFirst = classic::gui::GuiUserSettings::open(root.path());
        classic::gui::GuiUserSettingsChanges clearGameRoot;
        clearGameRoot.gameRoot = {true, std::nullopt};
        const auto cleared = classic::gui::GuiUserSettings::commit(root.path(), afterFirst.revision, clearGameRoot);
        QCOMPARE(cleared.status, QStringLiteral("committed"));

        emit SignalHub::instance().settingsChanged();
        QCoreApplication::processEvents();
        QCOMPARE(window.size(), activeSize);

        {
            QStringList warningTitles;
            QSet<QWidget*> dismissedBoxes;
            QTimer modalDriver;
            modalDriver.setInterval(10);
            QObject::connect(&modalDriver, &QTimer::timeout, &window, [&]() {
                for (QWidget* widget : QApplication::topLevelWidgets()) {
                    if (auto* box = qobject_cast<QMessageBox*>(widget)) {
                        if (!dismissedBoxes.contains(box)) {
                            dismissedBoxes.insert(box);
                            warningTitles.append(box->windowTitle());
                            box->accept();
                            return;
                        }
                    }
                }
            });

            QSignalSpy errorSpy(backupController, &BackupController::operationError);
            modalDriver.start();
            QTest::mouseClick(btnRemoveXse, Qt::LeftButton);
            QTRY_COMPARE_WITH_TIMEOUT(errorSpy.count(), 1, 15000);
            QTRY_COMPARE_WITH_TIMEOUT(warningTitles.size(), 1, 5000);
            QCOMPARE(warningTitles.at(0), QStringLiteral("Backup Error"));
            QVERIFY2(QFile::exists(backedUpLoader),
                     "Cleared gameRoot must not remove backups in the previously configured game folder");

            QTest::mouseClick(btnOpenBackups, Qt::LeftButton);
            modalDriver.stop();
            QCOMPARE(warningTitles.size(), 2);
            QCOMPARE(warningTitles.at(1), QStringLiteral("CLASSIC Backups Folder Unavailable"));
        }

        // Deleting User Settings and emitting settingsChanged must stay strictly read-only
        // (never re-bootstrapping CLASSIC Settings.yaml) and keep active window geometry intact.
        QVERIFY(QFile::remove(settingsPath));
        QVERIFY(!QFile::exists(settingsPath));

        emit SignalHub::instance().settingsChanged();
        QCoreApplication::processEvents();

        QVERIFY2(!QFile::exists(settingsPath),
                 "Post-startup reloadSettings() must never re-bootstrap a deleted User Settings document");
        QCOMPARE(window.size(), activeSize);
        QVERIFY(stagingEdit->text().isEmpty());
        QVERIFY(customEdit->text().isEmpty());
    }

    QVERIFY2(!QFile::exists(settingsPath),
             "Closing MainWindow after a missing-document reload must not recreate User Settings");
}

void GuiUserSettingsTests::mainwindow_settings_accept_and_reload_warn_once_on_degraded_settings()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    QVERIFY(QDir(root.path()).mkpath(QStringLiteral("CLASSIC Data")));

    MainWindow window(nullptr, root.path(), /*runStartup=*/false);
    const QSize activeSize(910, 710);
    window.resize(activeSize);
    QCOMPARE(window.size(), activeSize);

    QPushButton* settingsButton = nullptr;
    for (auto* button : window.findChildren<QPushButton*>()) {
        if (button->text() == QStringLiteral("SETTINGS")) {
            settingsButton = button;
            break;
        }
    }
    QVERIFY(settingsButton != nullptr);

    // Externally corrupt User Settings after startup.
    const QByteArray malformedYaml = QByteArrayLiteral(":::not valid yaml\n[\n");
    writeSettings(root.path(), malformedYaml);

    bool acceptedSettingsDialog = false;
    QStringList warningTitles;
    QSet<QWidget*> dismissedBoxes;
    QTimer modalDriver;
    modalDriver.setInterval(10);
    QObject::connect(&modalDriver, &QTimer::timeout, &window, [&]() {
        for (QWidget* widget : QApplication::topLevelWidgets()) {
            if (auto* box = qobject_cast<QMessageBox*>(widget)) {
                if (!dismissedBoxes.contains(box)) {
                    dismissedBoxes.insert(box);
                    warningTitles.append(box->windowTitle());
                    box->accept();
                    return;
                }
            }
        }
        if (!acceptedSettingsDialog) {
            for (QWidget* widget : QApplication::topLevelWidgets()) {
                if (auto* dlg = qobject_cast<SettingsDialog*>(widget)) {
                    acceptedSettingsDialog = true;
                    dlg->accept();
                    return;
                }
            }
        }
    });

    QSignalSpy settingsChangedSpy(&SignalHub::instance(), &SignalHub::settingsChanged);
    modalDriver.start();
    QTest::mouseClick(settingsButton, Qt::LeftButton);
    modalDriver.stop();

    QVERIFY2(acceptedSettingsDialog, "Clicking SETTINGS should open and allow accepting SettingsDialog");
    QCOMPARE(settingsChangedSpy.count(), 1);
    QCOMPARE(warningTitles, QStringList{QStringLiteral("User Settings Need Attention")});
    QCOMPARE(window.size(), activeSize);

    {
        QFile file(root.filePath(QStringLiteral("CLASSIC Settings.yaml")));
        QVERIFY(file.open(QIODevice::ReadOnly));
        QCOMPARE(file.readAll(), malformedYaml);
    }

    // Direct SignalHub::settingsChanged on degraded settings also warns exactly once and leaves bytes untouched.
    warningTitles.clear();
    dismissedBoxes.clear();
    modalDriver.start();
    emit SignalHub::instance().settingsChanged();
    modalDriver.stop();

    QCOMPARE(warningTitles, QStringList{QStringLiteral("User Settings Need Attention")});
    QCOMPARE(window.size(), activeSize);
    {
        QFile file(root.filePath(QStringLiteral("CLASSIC Settings.yaml")));
        QVERIFY(file.open(QIODevice::ReadOnly));
        QCOMPARE(file.readAll(), malformedYaml);
    }
}

void GuiUserSettingsTests::mainwindow_first_run_intake_commit_refreshes_downstream_via_reload_settings()
{
    const QString base = makeNonRestrictedTempBase();
    QTemporaryDir root(base + QStringLiteral("/mw-intake-XXXXXX"));
    QVERIFY(root.isValid());
    QVERIFY(QDir(root.path()).mkpath(QStringLiteral("CLASSIC Data")));

    const QString gameDir = root.filePath(QStringLiteral("Fallout4"));
    const QString docsDir = root.filePath(QStringLiteral("MyGamesFallout4"));
    const QString restrictedDocs = root.filePath(QStringLiteral("AppData/Fallout4"));
    const QString customDir = root.filePath(QStringLiteral("LateCustomReports"));
    QVERIFY(QDir().mkpath(gameDir));
    QVERIFY(QDir().mkpath(docsDir));
    QVERIFY(QDir().mkpath(restrictedDocs));
    // Intentionally leave customDir absent until GameSetupIntakeDialog is open so startup's
    // initial initResultsReportDir() skips it and only post-commit reloadSettings() discovers it.

    const QString customExe = gameDir + QStringLiteral("/Fallout4.exe");
    {
        QFile exe(customExe);
        QVERIFY(exe.open(QIODevice::WriteOnly));
        exe.write("stub");
    }
    {
        QFile loader(gameDir + QStringLiteral("/f4se_loader.exe"));
        QVERIFY(loader.open(QIODevice::WriteOnly));
        loader.write("loader-stub");
    }

    const QByteArray initialYaml =
        QStringLiteral("schema_version: \"1.0\"\n"
                       "CLASSIC_Settings:\n"
                       "  Update Check: false\n"
                       "  Managed Game: Fallout4\n"
                       "  Game Version: Original\n"
                       "  Game EXE Path: '%1'\n"
                       "  Documents Folder Path: '%2'\n"
                       "  SCAN Custom Path: '%3'\n")
            .arg(customExe, restrictedDocs, customDir)
            .toUtf8();
    writeSettings(root.path(), initialYaml);

    bool handledIntakeDialog = false;
    QTimer intakeDriver;
    intakeDriver.setInterval(10);
    QObject::connect(&intakeDriver, &QTimer::timeout, [&]() {
        if (handledIntakeDialog) {
            return;
        }
        for (QWidget* widget : QApplication::topLevelWidgets()) {
            auto* dialog = qobject_cast<GameSetupIntakeDialog*>(widget);
            if (!dialog) {
                continue;
            }
            auto* docsEdit = dialog->findChild<QLineEdit*>(QStringLiteral("docsFolderEdit"));
            auto* saveBtn = dialog->findChild<QPushButton*>(QStringLiteral("saveButton"));
            if (!docsEdit || !saveBtn) {
                continue;
            }

            // Create customDir + Autoscan Report right before accepting intake; only a post-commit
            // reloadSettings() -> applyLoadedSettings() -> initResultsReportDir() will pick it up.
            QVERIFY(QDir().mkpath(customDir));
            {
                QFile report(QDir(customDir).filePath(QStringLiteral("crash-intake-AUTOSCAN.md")));
                QVERIFY(report.open(QIODevice::WriteOnly | QIODevice::Truncate));
                report.write("# Intake Report\n");
            }

            docsEdit->setText(docsDir);
            QVERIFY(saveBtn->isEnabled());
            handledIntakeDialog = true;
            QTest::mouseClick(saveBtn, Qt::LeftButton);
            return;
        }
    });

    intakeDriver.start();
    MainWindow window(nullptr, root.path(), /*runStartup=*/true);
    intakeDriver.stop();

    QVERIFY2(handledIntakeDialog, "Expected checkFirstRunPaths() to open GameSetupIntakeDialog");

    auto* backupController = window.findChild<BackupController*>();
    auto* btnBackupXse = window.findChild<QPushButton*>(QStringLiteral("btnBackup_xse"));
    auto* reportListWidget = window.findChild<ReportListWidget*>();
    auto* reportList = reportListWidget ? reportListWidget->findChild<QListWidget*>() : nullptr;
    QVERIFY(backupController && btnBackupXse && reportListWidget && reportList);

    {
        QSignalSpy completedSpy(backupController, &BackupController::operationCompleted);
        QTest::mouseClick(btnBackupXse, Qt::LeftButton);
        QTRY_COMPARE_WITH_TIMEOUT(completedSpy.count(), 1, 15000);
        QVERIFY(QFile::exists(gameDir + QStringLiteral("/CLASSIC_Backups/XSE_Backup/f4se_loader.exe")));
    }

    const auto reopened = classic::gui::GuiUserSettings::open(root.path());
    QCOMPARE(QDir::cleanPath(reopened.gameSetup.gameRoot.value_or(QString{})), QDir::cleanPath(gameDir));
    QCOMPARE(QDir::cleanPath(reopened.gameSetup.documentsRoot.value_or(QString{})), QDir::cleanPath(docsDir));

    bool foundIntakeReport = false;
    for (int i = 0; i < reportList->count(); ++i) {
        if (reportList->item(i)->text().contains(QStringLiteral("crash-intake-AUTOSCAN.md"))) {
            foundIntakeReport = true;
            break;
        }
    }
    QVERIFY2(foundIntakeReport,
             "checkFirstRunPaths() commit should route through reloadSettings() so ResultsController refreshes");
}

void GuiUserSettingsTests::mainwindow_file_backup_disables_all_13_controls_pulses_progress_and_stays_responsive()
{
    const QString base = makeNonRestrictedTempBase();
    QTemporaryDir root(base + QStringLiteral("/mw-backup-ux-XXXXXX"));
    QVERIFY(root.isValid());
    QVERIFY(QDir(root.path()).mkpath(QStringLiteral("CLASSIC Data")));

    const QString gameDir = root.filePath(QStringLiteral("Fallout4"));
    const QString docsDir = root.filePath(QStringLiteral("MyGamesFallout4"));
    const QString exePath = gameDir + QStringLiteral("/Fallout4.exe");
    QVERIFY(QDir().mkpath(gameDir));
    QVERIFY(QDir().mkpath(docsDir));
    {
        QFile exe(exePath);
        QVERIFY(exe.open(QIODevice::WriteOnly | QIODevice::Truncate));
        exe.write("stub");
    }
    {
        QFile loader(gameDir + QStringLiteral("/f4se_loader.exe"));
        QVERIFY(loader.open(QIODevice::WriteOnly | QIODevice::Truncate));
        loader.write("loader-bytes");
    }

    const QByteArray yaml =
        QStringLiteral("schema_version: \"1.0\"\n"
                       "CLASSIC_Settings:\n"
                       "  Update Check: false\n"
                       "  Managed Game: Fallout4\n"
                       "  Game Version: Original\n"
                       "  Game Folder Path: '%1'\n"
                       "  Game EXE Path: '%2'\n"
                       "  Documents Folder Path: '%3'\n")
            .arg(gameDir, exePath, docsDir)
            .toUtf8();
    writeSettings(root.path(), yaml);

    MainWindow window(nullptr, root.path(), /*runStartup=*/false);
    auto* backupController = window.findChild<BackupController*>();
    auto* progressBar = window.findChild<QProgressBar*>();
    QVERIFY(backupController && progressBar);

    const QStringList expectedButtonNames = {
        QStringLiteral("btnBackup_xse"),       QStringLiteral("btnRestore_xse"),
        QStringLiteral("btnRemove_xse"),       QStringLiteral("btnBackup_reshade"),
        QStringLiteral("btnRestore_reshade"),  QStringLiteral("btnRemove_reshade"),
        QStringLiteral("btnBackup_vulkan"),    QStringLiteral("btnRestore_vulkan"),
        QStringLiteral("btnRemove_vulkan"),    QStringLiteral("btnBackup_enb"),
        QStringLiteral("btnRestore_enb"),      QStringLiteral("btnRemove_enb"),
        QStringLiteral("btnOpenClassicBackups"),
    };
    QList<QPushButton*> backupButtons;
    for (const QString& name : expectedButtonNames) {
        auto* btn = window.findChild<QPushButton*>(name);
        QVERIFY2(btn != nullptr, qPrintable(QStringLiteral("Missing File Backup button: %1").arg(name)));
        QVERIFY2(btn->isEnabled(), qPrintable(QStringLiteral("Button %1 should start enabled").arg(name)));
        backupButtons.append(btn);
    }
    QCOMPARE(backupButtons.size(), 13);

    auto* btnBackupXse = window.findChild<QPushButton*>(QStringLiteral("btnBackup_xse"));
    auto* btnRestoreVulkan = window.findChild<QPushButton*>(QStringLiteral("btnRestore_vulkan"));
    QVERIFY(btnBackupXse && btnRestoreVulkan);

    QCOMPARE(progressBar->minimum(), 0);
    QCOMPARE(progressBar->maximum(), 100);
    QCOMPARE(progressBar->value(), 0);

    // 1. Successful async backup: immediate non-blocking return, 13 buttons disabled, pulsing bar, then clean restore.
    {
        QSignalSpy completedSpy(backupController, &BackupController::operationCompleted);
        QSignalSpy errorSpy(backupController, &BackupController::operationError);

        QTest::mouseClick(btnBackupXse, Qt::LeftButton);
        QCOMPARE(completedSpy.count(), 0);
        for (const auto* btn : backupButtons) {
            QVERIFY2(!btn->isEnabled(),
                     qPrintable(QStringLiteral("Button %1 must be disabled while backup runs").arg(btn->objectName())));
        }
        QCOMPARE(progressBar->minimum(), 0);
        QCOMPARE(progressBar->maximum(), 0);
        QCOMPARE(progressBar->format(), QStringLiteral("Backing up Script Extender (XSE)..."));

        bool eventLoopTicked = false;
        QTimer::singleShot(0, &window, [&]() { eventLoopTicked = true; });

        QTRY_COMPARE_WITH_TIMEOUT(completedSpy.count(), 1, 15000);
        QVERIFY(eventLoopTicked);
        QCOMPARE(errorSpy.count(), 0);

        for (const auto* btn : backupButtons) {
            QVERIFY2(btn->isEnabled(),
                     qPrintable(QStringLiteral("Button %1 must re-enable after backup completes").arg(btn->objectName())));
        }
        QCOMPARE(progressBar->minimum(), 0);
        QCOMPARE(progressBar->maximum(), 100);
        QCOMPARE(progressBar->value(), 0);
        QCOMPARE(progressBar->format(), QStringLiteral("Script Extender (XSE) backup created (1 file)."));
        QVERIFY(QFile::exists(gameDir + QStringLiteral("/CLASSIC_Backups/XSE_Backup/f4se_loader.exe")));
    }

    // 2. Failing async restore: disables all 13 buttons and pulses bar while in flight, then re-enables and restores idle bar.
    {
        QStringList warningTitles;
        QSet<QWidget*> dismissedBoxes;
        QTimer modalDriver;
        modalDriver.setInterval(10);
        QObject::connect(&modalDriver, &QTimer::timeout, &window, [&]() {
            for (QWidget* widget : QApplication::topLevelWidgets()) {
                if (auto* box = qobject_cast<QMessageBox*>(widget)) {
                    if (!dismissedBoxes.contains(box)) {
                        dismissedBoxes.insert(box);
                        warningTitles.append(box->windowTitle());
                        box->accept();
                        return;
                    }
                }
            }
        });

        QSignalSpy errorSpy(backupController, &BackupController::operationError);
        modalDriver.start();
        QTest::mouseClick(btnRestoreVulkan, Qt::LeftButton);

        QCOMPARE(errorSpy.count(), 0);
        for (const auto* btn : backupButtons) {
            QVERIFY2(!btn->isEnabled(),
                     qPrintable(QStringLiteral("Button %1 must be disabled while restore runs").arg(btn->objectName())));
        }
        QCOMPARE(progressBar->minimum(), 0);
        QCOMPARE(progressBar->maximum(), 0);
        QCOMPARE(progressBar->format(), QStringLiteral("Restoring Vulkan backup..."));

        QTRY_COMPARE_WITH_TIMEOUT(errorSpy.count(), 1, 15000);
        QTRY_COMPARE_WITH_TIMEOUT(warningTitles.size(), 1, 5000);
        modalDriver.stop();

        QCOMPARE(warningTitles, QStringList{QStringLiteral("Backup Error")});
        for (const auto* btn : backupButtons) {
            QVERIFY2(btn->isEnabled(),
                     qPrintable(QStringLiteral("Button %1 must re-enable after backup error").arg(btn->objectName())));
        }
        QCOMPARE(progressBar->minimum(), 0);
        QCOMPARE(progressBar->maximum(), 100);
        QCOMPARE(progressBar->value(), 0);
        QVERIFY(progressBar->format().startsWith(QStringLiteral("Backup error: ")));
    }
}

void GuiUserSettingsTests::mainwindow_file_backup_preserves_active_scan_progress_bar()
{
    const QDir fixture(QStringLiteral(QT_TESTCASE_SOURCEDIR "/../../tests/fixtures/crash_log_scan_run"));
    const QString base = makeNonRestrictedTempBase();
    QTemporaryDir root(base + QStringLiteral("/mw-backup-scansafe-XXXXXX"));
    QVERIFY(root.isValid());

    const QString databases = root.filePath(QStringLiteral("CLASSIC Data/databases"));
    const QString crashLogsDir = root.filePath(QStringLiteral("Crash Logs"));
    const QString gameDir = root.filePath(QStringLiteral("Fallout4"));
    const QString docsDir = root.filePath(QStringLiteral("MyGamesFallout4"));
    const QString exePath = gameDir + QStringLiteral("/Fallout4.exe");
    QVERIFY(QDir().mkpath(databases));
    QVERIFY(QDir().mkpath(crashLogsDir));
    QVERIFY(QDir().mkpath(gameDir));
    QVERIFY(QDir().mkpath(docsDir));

    QVERIFY(QFile::copy(fixture.filePath(QStringLiteral("CLASSIC Data/databases/CLASSIC Main.yaml")),
                        QDir(databases).filePath(QStringLiteral("CLASSIC Main.yaml"))));
    QVERIFY(QFile::copy(fixture.filePath(QStringLiteral("CLASSIC Data/databases/CLASSIC Fallout4.yaml")),
                        QDir(databases).filePath(QStringLiteral("CLASSIC Fallout4.yaml"))));
    {
        QFile ignoreFile(root.filePath(QStringLiteral("CLASSIC Data/CLASSIC Ignore.yaml")));
        QVERIFY(ignoreFile.open(QIODevice::WriteOnly | QIODevice::Truncate));
        ignoreFile.write("CLASSIC_Ignore_Fallout4: [unterminated");
    }
    QVERIFY(QFile::copy(fixture.filePath(QStringLiteral("valid-crash.log")),
                        QDir(crashLogsDir).filePath(QStringLiteral("crash-scan-safe.log"))));
    {
        QFile exe(exePath);
        QVERIFY(exe.open(QIODevice::WriteOnly | QIODevice::Truncate));
        exe.write("stub");
    }
    {
        QFile loader(gameDir + QStringLiteral("/f4se_loader.exe"));
        QVERIFY(loader.open(QIODevice::WriteOnly | QIODevice::Truncate));
        loader.write("loader-bytes");
    }

    const QByteArray yaml =
        QStringLiteral("schema_version: \"1.0\"\n"
                       "CLASSIC_Settings:\n"
                       "  Update Check: false\n"
                       "  Managed Game: Fallout4\n"
                       "  Game Version: Original\n"
                       "  Game Folder Path: '%1'\n"
                       "  Game EXE Path: '%2'\n"
                       "  Documents Folder Path: '%3'\n")
            .arg(gameDir, exePath, docsDir)
            .toUtf8();
    writeSettings(root.path(), yaml);

    MainWindow window(nullptr, root.path(), /*runStartup=*/false);
    auto* scanController = window.findChild<ScanController*>();
    auto* gameFilesController = window.findChild<GameFilesController*>();
    auto* backupController = window.findChild<BackupController*>();
    auto* progressBar = window.findChild<QProgressBar*>();
    auto* btnScanCrashLogs = window.findChild<QPushButton*>(QStringLiteral("btnScanCrashLogs"));
    auto* btnScanGameFiles = window.findChild<QPushButton*>(QStringLiteral("btnScanGameFiles"));
    auto* btnBackupXse = window.findChild<QPushButton*>(QStringLiteral("btnBackup_xse"));
    auto* btnRestoreVulkan = window.findChild<QPushButton*>(QStringLiteral("btnRestore_vulkan"));
    auto* btnOpenBackups = window.findChild<QPushButton*>(QStringLiteral("btnOpenClassicBackups"));
    QVERIFY(scanController && gameFilesController && backupController && progressBar && btnScanCrashLogs &&
            btnScanGameFiles && btnBackupXse && btnRestoreVulkan && btnOpenBackups);

    // 1. Active Crash Log Scan Run owns progress bar: backup start, completion, and error
    //    must leave the active scan's range(0, 100) and value(42) intact.
    {
        bool verifiedDuringCrashScan = false;
        bool startRangePreserved = false;
        bool startFormatPreserved = false;
        bool buttonsDisabledDuringStart = false;
        bool completedRangePreserved = false;
        bool errorRangePreserved = false;
        bool buttonsReenabledAfterError = false;

        scanController->setLocalIgnoreRecoveryPrompt(
            [&](const classic::gui::ScanRunLocalIgnoreRecoveryPresentation&) {
                // Drain any queued ScanWorker progress events emitted before the pause so
                // the paused scan's progress bar state stays solely at (0, 100), 42.
                QCoreApplication::processEvents();
                emit scanController->scanProgress(42.0f, QStringLiteral("Analyzing logs"), 2, 5);
                if (progressBar->minimum() != 0 || progressBar->maximum() != 100 || progressBar->value() != 42) {
                    return classic::gui::ScanRunLocalIgnoreRecoveryChoice::Cancel;
                }

                // Trigger successful XSE backup while crash scan is paused and owns the progress bar.
                QEventLoop waitComplete;
                QTimer timeout;
                timeout.setSingleShot(true);
                QObject::connect(&timeout, &QTimer::timeout, &waitComplete, &QEventLoop::quit);
                QMetaObject::Connection conn = QObject::connect(
                    backupController, &BackupController::operationCompleted, &waitComplete, [&](const QString&) {
                        completedRangePreserved =
                            (progressBar->minimum() == 0 && progressBar->maximum() == 100 && progressBar->value() == 42);
                        waitComplete.quit();
                    });

                QTest::mouseClick(btnBackupXse, Qt::LeftButton);
                buttonsDisabledDuringStart = (!btnBackupXse->isEnabled() && !btnOpenBackups->isEnabled());
                startRangePreserved =
                    (progressBar->minimum() == 0 && progressBar->maximum() == 100 && progressBar->value() == 42);
                startFormatPreserved = progressBar->format().contains(QStringLiteral("42%"));

                timeout.start(15000);
                waitComplete.exec();
                QObject::disconnect(conn);

                // Trigger failing Vulkan restore while crash scan still owns the progress bar.
                QEventLoop waitError;
                QTimer errTimeout;
                errTimeout.setSingleShot(true);
                QObject::connect(&errTimeout, &QTimer::timeout, &waitError, &QEventLoop::quit);

                QSet<QWidget*> dismissedBoxes;
                QTimer modalDriver;
                modalDriver.setInterval(10);
                QObject::connect(&modalDriver, &QTimer::timeout, &window, [&]() {
                    for (QWidget* widget : QApplication::topLevelWidgets()) {
                        if (auto* box = qobject_cast<QMessageBox*>(widget)) {
                            if (!dismissedBoxes.contains(box)) {
                                dismissedBoxes.insert(box);
                                box->accept();
                                return;
                            }
                        }
                    }
                });
                QMetaObject::Connection errConn = QObject::connect(
                    backupController, &BackupController::operationError, &waitError, [&](const QString&) {
                        errorRangePreserved =
                            (progressBar->minimum() == 0 && progressBar->maximum() == 100 && progressBar->value() == 42);
                        buttonsReenabledAfterError = (btnBackupXse->isEnabled() && btnOpenBackups->isEnabled());
                        waitError.quit();
                    });

                modalDriver.start();
                QTest::mouseClick(btnRestoreVulkan, Qt::LeftButton);
                errTimeout.start(15000);
                waitError.exec();
                modalDriver.stop();
                QObject::disconnect(errConn);

                verifiedDuringCrashScan = true;
                return classic::gui::ScanRunLocalIgnoreRecoveryChoice::Cancel;
            });

        QSignalSpy cancelledSpy(scanController, &ScanController::scanCancelled);
        QTest::mouseClick(btnScanCrashLogs, Qt::LeftButton);
        QTRY_COMPARE_WITH_TIMEOUT(cancelledSpy.count(), 1, 15000);

        QVERIFY(verifiedDuringCrashScan);
        QVERIFY2(buttonsDisabledDuringStart, "File Backup buttons must still disable when a crash scan is active");
        QVERIFY2(startRangePreserved, "Starting backup must not clobber active crash scan progress bar range/value");
        QVERIFY2(startFormatPreserved, "Starting backup must not clobber active crash scan progress bar status text");
        QVERIFY2(completedRangePreserved, "Completing backup must not reset active crash scan progress bar range/value");
        QVERIFY2(errorRangePreserved, "Backup error must not reset active crash scan progress bar range/value");
        QVERIFY2(buttonsReenabledAfterError, "File Backup buttons must re-enable after error during active crash scan");
        QVERIFY(QFile::exists(gameDir + QStringLiteral("/CLASSIC_Backups/XSE_Backup/f4se_loader.exe")));

        // Once the crash scan itself ends, the progress bar returns to idle.
        QCOMPARE(progressBar->minimum(), 0);
        QCOMPARE(progressBar->maximum(), 100);
        QCOMPARE(progressBar->value(), 0);
    }

    // 2. Active Game Setup Report scan owns progress bar: starting backup must leave the
    //    Game Setup scan's progress bar range, value, and status text intact.
    {
        bool gameFilesFinished = false;
        int backupCompleted = 0;
        bool backupCompletedWhileGameScanActive = false;
        bool rangePreservedOnBackupCompleteWhileGameScanActive = true;
        int expectedMin = 0;
        int expectedMax = 100;
        int expectedVal = 0;

        QSet<QWidget*> dismissedDialogs;
        QTimer dialogDriver;
        dialogDriver.setInterval(10);
        QObject::connect(&dialogDriver, &QTimer::timeout, &window, [&]() {
            for (QWidget* widget : QApplication::topLevelWidgets()) {
                if (auto* dlg = qobject_cast<QDialog*>(widget)) {
                    if (dlg->windowTitle() == QStringLiteral("Game Setup Report") && !dismissedDialogs.contains(dlg)) {
                        dismissedDialogs.insert(dlg);
                        dlg->accept();
                        return;
                    }
                }
            }
        });

        QMetaObject::Connection gfProgConn = QObject::connect(
            gameFilesController, &GameFilesController::scanProgress, &window, [&](float, const QString&) {
                expectedMin = progressBar->minimum();
                expectedMax = progressBar->maximum();
                expectedVal = progressBar->value();
            });
        QMetaObject::Connection gfConn = QObject::connect(
            gameFilesController, &GameFilesController::scanFinished, &window,
            [&](const GameSetupScanDisplayResult&) { gameFilesFinished = true; });
        QMetaObject::Connection bConn = QObject::connect(
            backupController, &BackupController::operationCompleted, &window, [&](const QString&) {
                ++backupCompleted;
                if (!btnScanGameFiles->isEnabled()) {
                    backupCompletedWhileGameScanActive = true;
                    rangePreservedOnBackupCompleteWhileGameScanActive =
                        (progressBar->minimum() == expectedMin && progressBar->maximum() == expectedMax &&
                         progressBar->value() == expectedVal);
                }
            });

        dialogDriver.start();
        QTest::mouseClick(btnScanGameFiles, Qt::LeftButton);
        emit gameFilesController->scanProgress(65.0f, QStringLiteral("Checking textures"));
        QCOMPARE(progressBar->minimum(), 0);
        QCOMPARE(progressBar->maximum(), 100);
        QCOMPARE(progressBar->value(), 65);
        QVERIFY(progressBar->format().contains(QStringLiteral("65%")));

        // Start backup synchronously while Game Setup scan is guaranteed in flight.
        QTest::mouseClick(btnBackupXse, Qt::LeftButton);
        QVERIFY(!btnBackupXse->isEnabled());
        QVERIFY(!btnOpenBackups->isEnabled());
        QCOMPARE(progressBar->minimum(), 0);
        QCOMPARE(progressBar->maximum(), 100);
        QCOMPARE(progressBar->value(), 65);
        QVERIFY(progressBar->format().contains(QStringLiteral("65%")));

        QTRY_VERIFY_WITH_TIMEOUT(backupCompleted == 1 && gameFilesFinished, 15000);
        dialogDriver.stop();
        QObject::disconnect(gfProgConn);
        QObject::disconnect(gfConn);
        QObject::disconnect(bConn);

        if (backupCompletedWhileGameScanActive) {
            QVERIFY2(rangePreservedOnBackupCompleteWhileGameScanActive,
                     "Completing backup while Game Setup scan is active must preserve Game Setup progress bar range/value");
        }
        QVERIFY(btnBackupXse->isEnabled());
        QVERIFY(btnOpenBackups->isEnabled());
        QCOMPARE(progressBar->minimum(), 0);
        QCOMPARE(progressBar->maximum(), 100);
        QCOMPARE(progressBar->value(), 0);
    }
}

#include "test_suite_registry.h"
CLASSIC_GUI_REGISTER_QT_TEST("classic-gui-test-gui-user-settings", GuiUserSettingsTests)
#include "test_guiusersettings.moc"
