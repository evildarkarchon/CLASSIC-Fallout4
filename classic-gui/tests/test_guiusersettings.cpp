#include "core/guiusersettings.h"

#include <QDir>
#include <QFile>
#include <QTemporaryDir>
#include <QtTest>

namespace {

/// Writes one current-schema User Settings fixture into a temporary CLASSIC root.
void writeSettings(const QString& root, const QByteArray& content)
{
    QFile file(root + QStringLiteral("/CLASSIC Settings.yaml"));
    QVERIFY(file.open(QIODevice::WriteOnly | QIODevice::Truncate));
    QCOMPARE(file.write(content), content.size());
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
    /// Reading a missing document creates no file, while explicit bootstrap writes selected overrides.
    void missing_open_does_not_create_file_and_explicit_bootstrap_commits_overrides();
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
    changes.windowGeometry =
        classic::gui::GuiWindowGeometryChange{classic::gui::GuiWindow::Results, {false, 1280, 720}};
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
    changes.formIdDatabaseSave =
        classic::gui::GuiFormIdDatabaseSave{QStringLiteral("Fallout4"), {QStringLiteral("databases/replacement.db")}};

    const auto outcome = classic::gui::GuiUserSettings::commit(root.path(), before.revision, changes);

    QCOMPARE(outcome.status, QStringLiteral("committed"));
    const auto after = classic::gui::GuiUserSettings::open(root.path());
    QVERIFY(!after.update.updateCheck);
    QVERIFY(!after.frontend.autoSwitchAfterScan);
    const auto resultsGeometry = after.frontend.windowGeometry.value(classic::gui::GuiWindow::Results);
    QCOMPARE(resultsGeometry.width, 1280);
    QCOMPARE(resultsGeometry.height, 720);
    QVERIFY(!resultsGeometry.maximized);
    QCOMPARE(after.scan.gameVersion, QStringLiteral("NextGen"));
    QVERIFY(after.scan.fcxMode);
    QVERIFY(after.scan.simplifyLogs);
    QVERIFY(after.scan.formIdValueLookup);
    QVERIFY(!after.scan.moveUnsolvedLogs);
    QCOMPARE(after.scan.unsolvedLogsDestination.value(), QStringLiteral("E:/Unsolved"));
    QCOMPARE(after.scan.maxConcurrentScans, 8);
    QCOMPARE(after.scan.scanFormIdDatabases.value(QStringLiteral("Fallout4")),
             QStringList{QStringLiteral("databases/replacement.db")});
    QCOMPARE(after.scan.scanFormIdDatabases.value(QStringLiteral("Skyrim")),
             QStringList{QStringLiteral("databases/skyrim.db")});

    QFile persisted(root.filePath(QStringLiteral("CLASSIC Settings.yaml")));
    QVERIFY(persisted.open(QIODevice::ReadOnly));
    const QByteArray content = persisted.readAll();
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
    QCOMPARE(outcome.diagnostics.front().fieldPath.value(),
             QStringLiteral("/CLASSIC_Settings/Unsolved Logs Destination"));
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
    second.windowGeometry = classic::gui::GuiWindowGeometryChange{classic::gui::GuiWindow::Main, {true, 1600, 900}};
    const auto outcome = classic::gui::GuiUserSettings::commit(root.path(), stale.revision, second);

    QCOMPARE(outcome.status, QStringLiteral("conflict"));
    QCOMPARE(outcome.expectedRevision, stale.revision);
    QCOMPARE(outcome.actualRevision, newer.revision);
    QCOMPARE(classic::gui::GuiUserSettings::open(root.path()).scan.maxConcurrentScans, 4);
    const auto geometry =
        classic::gui::GuiUserSettings::open(root.path()).frontend.windowGeometry.value(classic::gui::GuiWindow::Main);
    QCOMPARE(geometry.width, 640);
    QCOMPARE(geometry.height, 500);
    QVERIFY(!geometry.maximized);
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

void GuiUserSettingsTests::missing_open_does_not_create_file_and_explicit_bootstrap_commits_overrides()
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
    const auto committed = classic::gui::GuiUserSettings::bootstrap(root.path(), changes);

    QCOMPARE(committed.status, QStringLiteral("committed"));
    QVERIFY(QFile::exists(settingsPath));

    const auto reopened = classic::gui::GuiUserSettings::open(root.path());
    QCOMPARE(reopened.classification, QStringLiteral("current"));
    QVERIFY(reopened.scan.fcxMode);
    QVERIFY(!reopened.frontend.autoSwitchAfterScan);

    // Bootstrapping a second time against an existing document must be rejected without overwriting it.
    classic::gui::GuiUserSettingsChanges conflicting;
    conflicting.fcxMode = false;
    const auto second = classic::gui::GuiUserSettings::bootstrap(root.path(), conflicting);
    QCOMPARE(second.status, QStringLiteral("rejected"));
    QVERIFY(!second.diagnostics.empty());
    QCOMPARE(second.diagnostics.front().code, QStringLiteral("bootstrap_base_not_missing"));
    QVERIFY(classic::gui::GuiUserSettings::open(root.path()).scan.fcxMode);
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
    QVERIFY(snapshot.revision != committed.revision);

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

    QCOMPARE(first.migrationStatus, QStringLiteral("not_required"));
    QVERIFY(first.migrationBackupPath.isEmpty());
    QVERIFY(first.migrationDiagnostics.empty());
    QCOMPARE(first.bootstrapStatus, QStringLiteral("bootstrapped"));
    QVERIFY(first.bootstrapRevision.startsWith(QStringLiteral("sha256:")));
    QVERIFY(first.bootstrapDiagnostics.empty());
    QVERIFY(QFile::exists(settingsPath));
    QCOMPARE(first.snapshot.classification, QStringLiteral("current"));
    QCOMPARE(first.snapshot.commitEligibility, QStringLiteral("eligible"));
    QCOMPARE(first.snapshot.revision, first.bootstrapRevision);
    QVERIFY(first.snapshot.diagnostics.empty());

    const auto second = classic::gui::GuiUserSettings::prepareInteractiveStartup(root.path());
    QCOMPARE(second.migrationStatus, QStringLiteral("not_required"));
    QCOMPARE(second.bootstrapStatus, QStringLiteral("not_required"));
    QVERIFY(second.bootstrapRevision.isEmpty());
    QVERIFY(second.bootstrapDiagnostics.empty());
    QCOMPARE(second.snapshot.revision, first.bootstrapRevision);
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

        QCOMPARE(outcome.migrationStatus, QStringLiteral("applied"));
        QVERIFY(!outcome.migrationBackupPath.isEmpty());
        QVERIFY(outcome.migrationDiagnostics.empty());
        QCOMPARE(outcome.bootstrapStatus, QStringLiteral("not_required"));
        QVERIFY(outcome.bootstrapDiagnostics.empty());
        QCOMPARE(outcome.snapshot.classification, QStringLiteral("current"));
        QCOMPARE(outcome.snapshot.commitEligibility, QStringLiteral("eligible"));
        QVERIFY(outcome.snapshot.revision.startsWith(QStringLiteral("sha256:")));
        QFile backup(outcome.migrationBackupPath);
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

        QCOMPARE(outcome.migrationStatus, QStringLiteral("applied"));
        QVERIFY(!outcome.migrationBackupPath.isEmpty());
        QVERIFY(outcome.migrationDiagnostics.empty());
        QCOMPARE(outcome.bootstrapStatus, QStringLiteral("not_required"));
        QVERIFY(outcome.bootstrapDiagnostics.empty());
        QCOMPARE(outcome.snapshot.classification, QStringLiteral("current"));
        QCOMPARE(outcome.snapshot.commitEligibility, QStringLiteral("eligible"));
        QVERIFY(!outcome.snapshot.update.updateCheck);
        QVERIFY(outcome.snapshot.scan.fcxMode);
        QVERIFY(outcome.snapshot.scan.simplifyLogs);
        QFile backup(outcome.migrationBackupPath);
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

        QCOMPARE(outcome.migrationStatus, QStringLiteral("not_required"));
        QVERIFY(outcome.migrationDiagnostics.empty());
        QCOMPARE(outcome.bootstrapStatus, QStringLiteral("not_required"));
        QVERIFY(outcome.bootstrapDiagnostics.empty());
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

    QCOMPARE(outcome.migrationStatus, QStringLiteral("not_required"));
    QVERIFY(outcome.migrationDiagnostics.empty());
    QCOMPARE(outcome.bootstrapStatus, QStringLiteral("failed"));
    QVERIFY(outcome.bootstrapRevision.isEmpty());
    QCOMPARE(outcome.bootstrapDiagnostics.size(), std::size_t{1});
    QVERIFY(!outcome.bootstrapDiagnostics.front().code.isEmpty());
    QVERIFY(!outcome.bootstrapDiagnostics.front().message.isEmpty());
    QVERIFY(!QDir(nonexistent).exists());

    const auto defaults = classic::gui::GuiUserSettings::publishedDefaults();
    QCOMPARE(outcome.snapshot.classification, QStringLiteral("missing"));
    QCOMPARE(outcome.snapshot.revision, QStringLiteral("missing"));
    QCOMPARE(outcome.snapshot.update.updateCheck, defaults.update.updateCheck);
    QCOMPARE(outcome.snapshot.frontend.autoSwitchAfterScan, defaults.frontend.autoSwitchAfterScan);
}

QTEST_MAIN(GuiUserSettingsTests)
#include "test_guiusersettings.moc"
