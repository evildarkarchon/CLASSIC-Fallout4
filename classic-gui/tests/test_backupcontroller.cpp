#include "controllers/backupcontroller.h"
#include "core/threadmanager.h"

#include <QDir>
#include <QFile>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QTimer>
#include <QtTest/QtTest>

namespace {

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

} // namespace

class BackupControllerTests : public QObject {
    Q_OBJECT

private slots:
    void async_backup_restore_and_remove_run_off_gui_thread_and_reap_worker();
    void stateless_per_call_game_root_and_error_reaping();
    void concurrent_requests_while_busy_are_ignored_until_operation_completes();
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
    QCOMPARE(startedSpy.at(0).at(0).toString(), QStringLiteral("Backing up Script Extender (XSE)..."));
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
    QCOMPARE(startedSpy.at(1).at(0).toString(), QStringLiteral("Backing up ReShade..."));
    QTRY_COMPARE_WITH_TIMEOUT(completedSpy.count(), 2, 15000);
    QVERIFY(QFile::exists(QDir(gameDir).filePath(QStringLiteral("CLASSIC_Backups/ReShade_Backup/dxgi.dll"))));

    // Error must also release the busy guard so subsequent operations run.
    controller.backup(QString(), QStringLiteral("vulkan"));
    QTRY_COMPARE_WITH_TIMEOUT(errorSpy.count(), 1, 15000);

    controller.remove(gameDir, QStringLiteral("reshade"));
    QTRY_COMPARE_WITH_TIMEOUT(completedSpy.count(), 3, 15000);
    QVERIFY(!QDir(QDir(gameDir).filePath(QStringLiteral("CLASSIC_Backups/ReShade_Backup"))).exists());
}

#include "test_suite_registry.h"
CLASSIC_GUI_REGISTER_QT_GUILESS_TEST("classic-gui-test-backupcontroller", BackupControllerTests)
#include "test_backupcontroller.moc"
