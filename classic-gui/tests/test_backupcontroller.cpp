#include "app/mainwindow.h"
#include "controllers/backupcontroller.h"
#include "controllers/gamefilescontroller.h"
#include "controllers/scancontroller.h"
#include "core/threadmanager.h"
#include "qt_test_helpers.h"

#include <QApplication>
#include <QDialog>
#include <QDir>
#include <QEventLoop>
#include <QFile>
#include <QProgressBar>
#include <QPushButton>
#include <QSet>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QTimer>
#include <QtTest/QtTest>

namespace {

using classic::gui::test::ScopedModalMessageBoxDriver;

void writeFixtureFile(const QString& path, const QByteArray& bytes)
{
    QFile file(path);
    QVERIFY(file.open(QIODevice::WriteOnly | QIODevice::Truncate));
    QCOMPARE(file.write(bytes), bytes.size());
}

QByteArray readFixtureFile(const QString& path)
{
    QFile file(path);
    if (!file.open(QIODevice::ReadOnly)) {
        return {};
    }
    return file.readAll();
}

/// Creates a QTemporaryDir outside Windows %TEMP% (AppData\Local\Temp) so
/// core restricted-system-path checks treat fixture directories as valid game/docs folders.
QString makeNonRestrictedTempBase()
{
    const QString base = QDir::cleanPath(QStringLiteral(QT_TESTCASE_SOURCEDIR "/../../target/tmp-gui-backup-tests"));
    QDir().mkpath(base);
    return base;
}

} // namespace

class BackupControllerTests : public QObject {
    Q_OBJECT

private slots:
    void async_backup_restore_and_remove_run_off_gui_thread_and_reap_worker();
    void stateless_per_call_game_root_and_error_reaping();
    void concurrent_requests_while_busy_are_ignored_until_operation_completes();
    /// Clicking File Backup actions runs asynchronously without blocking the event loop,
    /// disables all 13 File Backup tab controls while in flight, pulses the idle progress bar,
    /// and restores controls and idle progress bar on completion or error.
    void mainwindow_file_backup_disables_all_13_controls_pulses_progress_and_stays_responsive();
    /// Running a File Backup operation while a Crash Log Scan Run or Game Setup Report scan
    /// owns the unified status-bar progress bar leaves the active scan's range and value intact.
    void mainwindow_file_backup_preserves_active_scan_progress_bar();
};

void BackupControllerTests::async_backup_restore_and_remove_run_off_gui_thread_and_reap_worker()
{
    QTemporaryDir tempRoot;
    QVERIFY(tempRoot.isValid());

    const QString gameDir = tempRoot.filePath(QStringLiteral("GameInstall"));
    QVERIFY(QDir().mkpath(gameDir));

    const QString loaderPath = QDir(gameDir).filePath(QStringLiteral("f4se_loader.exe"));
    const QByteArray originalBytes = QByteArrayLiteral("original-f4se-loader-payload");
    writeFixtureFile(loaderPath, originalBytes);

    ThreadManager threadManager;
    BackupController controller(&threadManager);

    QSignalSpy startedSpy(&controller, &BackupController::operationStarted);
    QSignalSpy completedSpy(&controller, &BackupController::operationCompleted);
    QSignalSpy errorSpy(&controller, &BackupController::operationError);

    bool runningDuringCompleted = true;
    connect(&controller, &BackupController::operationCompleted, this, [&](const QString&) {
        runningDuringCompleted = threadManager.isRunning(QStringLiteral("backup_operation"));
    });

    // 1. Async BACKUP
    controller.backup(gameDir, QStringLiteral("xse"));
    QCOMPARE(startedSpy.count(), 1);
    QCOMPARE(startedSpy.at(0).at(0).toString(), QStringLiteral("Creating Script Extender (XSE) backup..."));
    QCOMPARE(completedSpy.count(), 0); // Queued from worker thread; never synchronous on GUI thread.

    bool eventLoopTicked = false;
    QTimer::singleShot(0, this, [&]() { eventLoopTicked = true; });

    QTRY_COMPARE_WITH_TIMEOUT(completedSpy.count(), 1, 15000);
    QVERIFY(eventLoopTicked);
    QCOMPARE(errorSpy.count(), 0);
    QCOMPARE(completedSpy.at(0).at(0).toString(), QStringLiteral("Script Extender (XSE) backup created (1 file)."));
    QVERIFY2(!runningDuringCompleted,
             "ThreadManager::isRunning(\"backup_operation\") must be false when operationCompleted reaches listeners");
    QVERIFY(!threadManager.isRunning(QStringLiteral("backup_operation")));

    const QString backupDir = QDir(gameDir).filePath(QStringLiteral("CLASSIC_Backups/XSE_Backup"));
    const QString backedUpLoader = QDir(backupDir).filePath(QStringLiteral("f4se_loader.exe"));
    QVERIFY(QFile::exists(backedUpLoader));
    QCOMPARE(readFixtureFile(backedUpLoader), originalBytes);

    // 2. Async RESTORE
    writeFixtureFile(loaderPath, QByteArrayLiteral("modified-loader"));
    QCOMPARE(readFixtureFile(loaderPath), QByteArrayLiteral("modified-loader"));
    runningDuringCompleted = true;

    controller.restore(gameDir, QStringLiteral("xse"));
    QCOMPARE(startedSpy.count(), 2);
    QCOMPARE(startedSpy.at(1).at(0).toString(), QStringLiteral("Restoring Script Extender (XSE) backup..."));
    QCOMPARE(completedSpy.count(), 1);

    QTRY_COMPARE_WITH_TIMEOUT(completedSpy.count(), 2, 15000);
    QCOMPARE(errorSpy.count(), 0);
    QCOMPARE(completedSpy.at(1).at(0).toString(), QStringLiteral("Script Extender (XSE) backup restored (1 file)."));
    QVERIFY2(!runningDuringCompleted,
             "ThreadManager::isRunning(\"backup_operation\") must be false after restore completion");
    QCOMPARE(readFixtureFile(loaderPath), originalBytes);

    // 3. Async REMOVE
    runningDuringCompleted = true;
    controller.remove(gameDir, QStringLiteral("xse"));
    QCOMPARE(startedSpy.count(), 3);
    QCOMPARE(startedSpy.at(2).at(0).toString(), QStringLiteral("Removing Script Extender (XSE) backup..."));
    QCOMPARE(completedSpy.count(), 2);

    QTRY_COMPARE_WITH_TIMEOUT(completedSpy.count(), 3, 15000);
    QCOMPARE(errorSpy.count(), 0);
    QCOMPARE(completedSpy.at(2).at(0).toString(), QStringLiteral("Script Extender (XSE) backup removed."));
    QVERIFY2(!runningDuringCompleted,
             "ThreadManager::isRunning(\"backup_operation\") must be false after remove completion");
    QVERIFY(!QDir(backupDir).exists());
}

void BackupControllerTests::stateless_per_call_game_root_and_error_reaping()
{
    QTemporaryDir tempRoot;
    QVERIFY(tempRoot.isValid());

    const QString gameDirA = tempRoot.filePath(QStringLiteral("GameA"));
    const QString gameDirB = tempRoot.filePath(QStringLiteral("GameB"));
    QVERIFY(QDir().mkpath(gameDirA));
    QVERIFY(QDir().mkpath(gameDirB));

    writeFixtureFile(QDir(gameDirA).filePath(QStringLiteral("f4se_loader.exe")), QByteArrayLiteral("payload-A"));
    writeFixtureFile(QDir(gameDirB).filePath(QStringLiteral("f4se_loader.exe")), QByteArrayLiteral("payload-B"));

    ThreadManager threadManager;
    BackupController controller(&threadManager);

    QSignalSpy completedSpy(&controller, &BackupController::operationCompleted);
    QSignalSpy errorSpy(&controller, &BackupController::operationError);

    bool runningDuringError = true;
    connect(&controller, &BackupController::operationError, this, [&](const QString&) {
        runningDuringError = threadManager.isRunning(QStringLiteral("backup_operation"));
    });

    // Target GameA
    controller.backup(gameDirA, QStringLiteral("xse"));
    QTRY_COMPARE_WITH_TIMEOUT(completedSpy.count(), 1, 15000);
    QCOMPARE(errorSpy.count(), 0);

    const QString backupA = QDir(gameDirA).filePath(QStringLiteral("CLASSIC_Backups/XSE_Backup/f4se_loader.exe"));
    const QString backupB = QDir(gameDirB).filePath(QStringLiteral("CLASSIC_Backups/XSE_Backup/f4se_loader.exe"));
    QCOMPARE(readFixtureFile(backupA), QByteArrayLiteral("payload-A"));
    QVERIFY(!QFile::exists(backupB));

    // Target GameB with the same stateless controller
    controller.backup(gameDirB, QStringLiteral("xse"));
    QTRY_COMPARE_WITH_TIMEOUT(completedSpy.count(), 2, 15000);
    QCOMPARE(errorSpy.count(), 0);
    QCOMPARE(readFixtureFile(backupA), QByteArrayLiteral("payload-A"));
    QCOMPARE(readFixtureFile(backupB), QByteArrayLiteral("payload-B"));

    // Empty gameRoot must fail cleanly, reap before emitting operationError, and never touch GameA/GameB
    runningDuringError = true;
    controller.backup(QString(), QStringLiteral("xse"));
    QTRY_COMPARE_WITH_TIMEOUT(errorSpy.count(), 1, 15000);
    QVERIFY2(!runningDuringError,
             "ThreadManager::isRunning(\"backup_operation\") must be false when operationError reaches listeners");
    QVERIFY(!threadManager.isRunning(QStringLiteral("backup_operation")));
    QVERIFY(errorSpy.at(0).at(0).toString().contains(QStringLiteral("Game folder is not configured")));
    QCOMPARE(readFixtureFile(backupA), QByteArrayLiteral("payload-A"));
    QCOMPARE(readFixtureFile(backupB), QByteArrayLiteral("payload-B"));

    // Empty gameRoot remove must also fail cleanly without removing GameA/GameB backups
    runningDuringError = true;
    controller.remove(QString(), QStringLiteral("xse"));
    QTRY_COMPARE_WITH_TIMEOUT(errorSpy.count(), 2, 15000);
    QVERIFY2(!runningDuringError,
             "ThreadManager::isRunning(\"backup_operation\") must be false on remove error");
    QVERIFY(QFile::exists(backupA));
    QVERIFY(QFile::exists(backupB));
}

void BackupControllerTests::concurrent_requests_while_busy_are_ignored_until_operation_completes()
{
    QTemporaryDir tempRoot;
    QVERIFY(tempRoot.isValid());

    const QString gameDir = tempRoot.filePath(QStringLiteral("GameInstall"));
    QVERIFY(QDir().mkpath(gameDir));
    writeFixtureFile(QDir(gameDir).filePath(QStringLiteral("f4se_loader.exe")), QByteArrayLiteral("xse-data"));
    writeFixtureFile(QDir(gameDir).filePath(QStringLiteral("dxgi.dll")), QByteArrayLiteral("reshade-data"));

    ThreadManager threadManager;
    BackupController controller(&threadManager);

    QSignalSpy startedSpy(&controller, &BackupController::operationStarted);
    QSignalSpy completedSpy(&controller, &BackupController::operationCompleted);
    QSignalSpy errorSpy(&controller, &BackupController::operationError);

    // Attempt re-entrant operations from inside operationStarted itself.
    bool triedReentrant = false;
    connect(&controller, &BackupController::operationStarted, this, [&](const QString&) {
        if (!triedReentrant) {
            triedReentrant = true;
            controller.restore(gameDir, QStringLiteral("xse"));
            controller.remove(gameDir, QStringLiteral("xse"));
        }
    });

    // Launch first backup and immediately issue an overlapping second request before returning to the event loop.
    controller.backup(gameDir, QStringLiteral("xse"));
    controller.backup(gameDir, QStringLiteral("reshade"));

    QCOMPARE(startedSpy.count(), 1);
    QTRY_COMPARE_WITH_TIMEOUT(completedSpy.count(), 1, 15000);
    QCoreApplication::processEvents();
    QCOMPARE(startedSpy.count(), 1);
    QCOMPARE(completedSpy.count(), 1);
    QCOMPARE(errorSpy.count(), 0);
    QVERIFY(QFile::exists(QDir(gameDir).filePath(QStringLiteral("CLASSIC_Backups/XSE_Backup/f4se_loader.exe"))));
    QVERIFY(!QDir(QDir(gameDir).filePath(QStringLiteral("CLASSIC_Backups/ReShade_Backup"))).exists());

    // Once completed, busy guard releases and subsequent requests succeed.
    controller.backup(gameDir, QStringLiteral("reshade"));
    QCOMPARE(startedSpy.count(), 2);
    QCOMPARE(startedSpy.at(1).at(0).toString(), QStringLiteral("Creating ReShade backup..."));
    QTRY_COMPARE_WITH_TIMEOUT(completedSpy.count(), 2, 15000);
    QVERIFY(QFile::exists(QDir(gameDir).filePath(QStringLiteral("CLASSIC_Backups/ReShade_Backup/dxgi.dll"))));

    // Error must also release the busy guard so subsequent operations run.
    controller.backup(QString(), QStringLiteral("vulkan"));
    QTRY_COMPARE_WITH_TIMEOUT(errorSpy.count(), 1, 15000);

    controller.remove(gameDir, QStringLiteral("reshade"));
    QTRY_COMPARE_WITH_TIMEOUT(completedSpy.count(), 3, 15000);
    QVERIFY(!QDir(QDir(gameDir).filePath(QStringLiteral("CLASSIC_Backups/ReShade_Backup"))).exists());
}

void BackupControllerTests::mainwindow_file_backup_disables_all_13_controls_pulses_progress_and_stays_responsive()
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
    writeFixtureFile(exePath, QByteArrayLiteral("stub"));
    writeFixtureFile(gameDir + QStringLiteral("/f4se_loader.exe"), QByteArrayLiteral("loader-bytes"));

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
    writeFixtureFile(root.filePath(QStringLiteral("CLASSIC Settings.yaml")), yaml);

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
        QCOMPARE(progressBar->format(), QStringLiteral("Creating Script Extender (XSE) backup..."));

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
        ScopedModalMessageBoxDriver modalDriver(&window);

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
        QTRY_COMPARE_WITH_TIMEOUT(modalDriver.titles.size(), 1, 5000);
        modalDriver.stop();

        QCOMPARE(modalDriver.titles, QStringList{QStringLiteral("Backup Error")});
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

void BackupControllerTests::mainwindow_file_backup_preserves_active_scan_progress_bar()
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
    writeFixtureFile(root.filePath(QStringLiteral("CLASSIC Data/CLASSIC Ignore.yaml")),
                     QByteArrayLiteral("CLASSIC_Ignore_Fallout4: [unterminated"));
    QVERIFY(QFile::copy(fixture.filePath(QStringLiteral("valid-crash.log")),
                        QDir(crashLogsDir).filePath(QStringLiteral("crash-scan-safe.log"))));
    writeFixtureFile(exePath, QByteArrayLiteral("stub"));
    writeFixtureFile(gameDir + QStringLiteral("/f4se_loader.exe"), QByteArrayLiteral("loader-bytes"));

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
    writeFixtureFile(root.filePath(QStringLiteral("CLASSIC Settings.yaml")), yaml);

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

                ScopedModalMessageBoxDriver modalDriver(&window);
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
CLASSIC_GUI_REGISTER_QT_TEST("classic-gui-test-backupcontroller", BackupControllerTests)
#include "test_backupcontroller.moc"
