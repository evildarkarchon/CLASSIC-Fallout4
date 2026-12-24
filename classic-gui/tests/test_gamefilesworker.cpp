#include "app/mainwindow.h"
#include "controllers/gamefilescontroller.h"
#include "core/threadmanager.h"
#include "workers/gamefilesworker.h"
#include "workers/scanrunpresentation.h"

#include <QDialog>
#include <QDir>
#include <QDirIterator>
#include <QFile>
#include <QFileInfo>
#include <QLabel>
#include <QPlainTextEdit>
#include <QPushButton>
#include <QTemporaryDir>
#include <QtTest/QtTest>

namespace {

bool copyDirectoryTree(const QString& sourceDir, const QString& destDir)
{
    if (!QDir().mkpath(destDir)) {
        return false;
    }

    QDirIterator it(sourceDir, QDir::Files | QDir::NoDotAndDotDot, QDirIterator::Subdirectories);
    const QDir sourceRoot(sourceDir);
    while (it.hasNext()) {
        const QString srcFile = it.next();
        const QString relPath = sourceRoot.relativeFilePath(srcFile);
        const QString dstFile = QDir(destDir).filePath(relPath);
        if (!QDir().mkpath(QFileInfo(dstFile).absolutePath())) {
            return false;
        }
        if (!QFile::copy(srcFile, dstFile)) {
            return false;
        }
    }
    return true;
}

} // namespace

class GameFilesWorkerTests : public QObject {
    Q_OBJECT

private slots:
    void do_scan_reports_non_compliant_dds_and_ba2_textures_in_finished_signal_and_report();
    void do_scan_preserves_display_content_and_report_body_on_write_failure();
    void completion_dialog_renders_core_display_content_and_toggles_file_buttons();
    void controller_reaps_worker_before_emitting_scan_finished_data();
    void controller_reaps_worker_before_emitting_scan_finished();
};

void GameFilesWorkerTests::do_scan_reports_non_compliant_dds_and_ba2_textures_in_finished_signal_and_report()
{
    QTemporaryDir installRoot;
    QVERIFY(installRoot.isValid());

    const QString fixtureDataDir =
        QDir::cleanPath(QStringLiteral(QT_TESTCASE_SOURCEDIR "/../../tests/fixtures/texture_compliance/Data"));
    QVERIFY2(QDir(fixtureDataDir).exists(),
             qPrintable(QStringLiteral("Missing fixture Data directory: %1").arg(fixtureDataDir)));

    const QString gameRoot = installRoot.filePath(QStringLiteral("Game"));
    const QString docsRoot = installRoot.filePath(QStringLiteral("Docs"));
    QVERIFY(copyDirectoryTree(fixtureDataDir, QDir(gameRoot).filePath(QStringLiteral("Data"))));
    QVERIFY(QDir().mkpath(docsRoot));

    const QString gameExe = QDir(gameRoot).filePath(QStringLiteral("Starfield.exe"));
    {
        QFile exeFile(gameExe);
        QVERIFY(exeFile.open(QIODevice::WriteOnly | QIODevice::Truncate));
        QVERIFY(exeFile.write("not a PE executable\n") > 0);
    }

    // Point User Settings at the staged fixture game tree.
    QFile settingsFile(installRoot.filePath(QStringLiteral("CLASSIC Settings.yaml")));
    QVERIFY(settingsFile.open(QIODevice::WriteOnly | QIODevice::Truncate | QIODevice::Text));
    const QString settingsYaml = QStringLiteral(
                                     "schema_version: \"1.0\"\n"
                                     "CLASSIC_Settings:\n"
                                     "  Managed Game: Starfield\n"
                                     "  Game Version: Original\n"
                                     "  Game Folder Path: '%1'\n"
                                     "  Game EXE Path: '%2'\n"
                                     "  Documents Folder Path: '%3'\n")
                                     .arg(gameRoot, gameExe, docsRoot);
    QVERIFY(settingsFile.write(settingsYaml.toUtf8()) > 0);
    settingsFile.close();

    GameFilesWorker worker;
    int finishedCount = 0;
    int errorCount = 0;
    GameSetupScanDisplayResult result;
    QString workerError;

    connect(&worker, &GameFilesWorker::finished, this, [&](const GameSetupScanDisplayResult& emitted) {
        ++finishedCount;
        result = emitted;
    });
    connect(&worker, &GameFilesWorker::error, this, [&](const QString& message) {
        ++errorCount;
        workerError = message;
    });

    worker.doScan(installRoot.path());

    QVERIFY2(errorCount == 0, qPrintable(QStringLiteral("Unexpected worker error: %1").arg(workerError)));
    QCOMPARE(finishedCount, 1);
    QVERIFY2(result.reportWritten, qPrintable(QStringLiteral("Report write failed: %1").arg(result.writeError)));
    QVERIFY(result.writeError.isEmpty());
    QVERIFY(result.requiresAttention);
    QCOMPARE(result.severity, QStringLiteral("warning"));
    QCOMPARE(result.totalChecks, 13u);
    QCOMPARE(result.passedChecks + result.warningChecks + result.failedChecks + result.actionRequiredChecks +
                 result.skippedChecks + result.unsupportedChecks,
             result.totalChecks);
    QVERIFY(result.failedChecks >= 1u);
    QVERIFY(result.headline.startsWith(QStringLiteral("Game Setup scan completed: 13 checks (issues found)")));
    QVERIFY(result.headline.endsWith(result.reportFilename));
    QCOMPARE(result.detailLines.size(), 3);
    QVERIFY(result.detailLines[0].startsWith(QStringLiteral("Status: ")));
    QVERIFY(result.detailLines[1].startsWith(QStringLiteral("Checks: 13 total (")));
    QVERIFY(result.detailLines[2].startsWith(QStringLiteral("Saved to: ")));
    QVERIFY(result.reportFilename.startsWith(QStringLiteral("GameFiles-")));
    QVERIFY(result.reportFilename.endsWith(QStringLiteral(".md")));
    QVERIFY(!result.reportFilename.endsWith(QStringLiteral("-AUTOSCAN.md")));
    QVERIFY(!result.reportFilename.contains(QLatin1Char('_')));
    QVERIFY(!result.reportBody.startsWith(QStringLiteral("# Game Files Scan Report")));

    const QString reportPath =
        QDir(installRoot.filePath(QStringLiteral("Game Setup Reports"))).filePath(result.reportFilename);
    QCOMPARE(QDir::cleanPath(result.reportPath), QDir::cleanPath(reportPath));
    QFile reportFile(reportPath);
    QVERIFY(reportFile.open(QIODevice::ReadOnly | QIODevice::Text));
    const QString reportMarkdown = QString::fromUtf8(reportFile.readAll());
    QVERIFY(reportMarkdown.startsWith(QStringLiteral("# Game Files Scan Report\n\n")));

    for (const QString& expected : {
             QStringLiteral("[failed] texture_dimensions:"),
             QStringLiteral("Data/Textures/invalid_1023x511.dds (1023x511"),
             QStringLiteral("Data/Textures/invalid_1023x512.dds (1023x512"),
             QStringLiteral("Data/Textures/invalid_1022x512.dds (1022x512"),
             QStringLiteral("Data/Textures/invalid_0x512.dds (0x512"),
             QStringLiteral("Data/Textures/corrupt_header.dds (corrupt header:"),
             QStringLiteral("Data/FixtureMod - Textures.ba2 :: textures/fixture/invalid_1023x511.dds (1023x511"),
             QStringLiteral("Data/FixtureMod - Textures.ba2 :: textures/fixture/invalid_1023x512.dds (1023x512"),
             QStringLiteral("Data/FixtureMod - Textures.ba2 :: textures/fixture/invalid_1022x512.dds (1022x512"),
             QStringLiteral("Data/FixtureMod - Textures.ba2 :: textures/fixture/invalid_0x512.dds (0x512"),
             QStringLiteral("Data/Corrupt - Textures.ba2 (corrupt header:"),
         }) {
        QVERIFY2(result.reportBody.contains(expected),
                 qPrintable(QStringLiteral("Expected %1 in worker report_body:\n%2").arg(expected, result.reportBody)));
        QVERIFY2(reportMarkdown.contains(expected),
                 qPrintable(QStringLiteral("Expected %1 in saved report:\n%2").arg(expected, reportMarkdown)));
    }

    for (const QString& omitted : {
             QStringLiteral("valid_1024x512.dds"),
             QStringLiteral("valid_1024x1024_dx10.dds"),
             QStringLiteral("valid_1024x1024.dds"),
             QStringLiteral("FixtureMod - Main.ba2"),
         }) {
        QVERIFY2(!result.reportBody.contains(omitted),
                 qPrintable(QStringLiteral("Unexpected compliant/GNRL entry %1 in worker output").arg(omitted)));
        QVERIFY2(!reportMarkdown.contains(omitted),
                 qPrintable(QStringLiteral("Unexpected compliant/GNRL entry %1 in saved report").arg(omitted)));
    }
}

void GameFilesWorkerTests::do_scan_preserves_display_content_and_report_body_on_write_failure()
{
    QTemporaryDir installRoot;
    QVERIFY(installRoot.isValid());

    // Place a regular file where `Game Setup Reports` directory belongs to force write failure.
    QFile blocker(installRoot.filePath(QStringLiteral("Game Setup Reports")));
    QVERIFY(blocker.open(QIODevice::WriteOnly | QIODevice::Truncate));
    QVERIFY(blocker.write("blocker") > 0);
    blocker.close();

    GameFilesWorker worker;
    int finishedCount = 0;
    int errorCount = 0;
    GameSetupScanDisplayResult result;

    connect(&worker, &GameFilesWorker::finished, this, [&](const GameSetupScanDisplayResult& emitted) {
        ++finishedCount;
        result = emitted;
    });
    connect(&worker, &GameFilesWorker::error, this, [&](const QString&) { ++errorCount; });

    worker.doScan(installRoot.path());

    QCOMPARE(errorCount, 0);
    QCOMPARE(finishedCount, 1);
    QVERIFY(!result.reportWritten);
    QCOMPARE(result.severity, QStringLiteral("warning"));
    QVERIFY(result.reportPath.isEmpty());
    QVERIFY(result.reportFilename.isEmpty());
    QVERIFY(!result.writeError.isEmpty());
    QVERIFY(result.headline.endsWith(QStringLiteral(" — report not saved")));
    QVERIFY(result.totalChecks > 0u);
    QVERIFY(!result.detailLines.isEmpty());
    QVERIFY(result.detailLines.last().startsWith(QStringLiteral("Could not save report: ")));
    QVERIFY(result.reportBody.contains(QStringLiteral("Game Setup Intake:")));
}

void GameFilesWorkerTests::completion_dialog_renders_core_display_content_and_toggles_file_buttons()
{
    GameSetupScanDisplayResult saved;
    saved.severity = QStringLiteral("success");
    saved.statusLabel = QStringLiteral("ready");
    saved.headline = QStringLiteral("Game Setup scan completed: 1 check — GameFiles-2026-04-15-09-30-45.md");
    saved.detailLines = {
        QStringLiteral("Status: ready"),
        QStringLiteral("Checks: 1 total (1 passed, 0 warnings, 0 failed)"),
        QStringLiteral("Saved to: C:\\CLASSIC\\Game Setup Reports\\GameFiles-2026-04-15-09-30-45.md"),
    };
    saved.reportWritten = true;
    saved.reportPath = QStringLiteral("C:\\CLASSIC\\Game Setup Reports\\GameFiles-2026-04-15-09-30-45.md");
    saved.reportFilename = QStringLiteral("GameFiles-2026-04-15-09-30-45.md");
    saved.reportBody = QStringLiteral("Game Setup Intake: Fallout4 (ready)\n[passed] game_path: ok\n");

    auto savedDialog = MainWindow::createGameSetupReportDialog(saved);
    auto* savedHeader = savedDialog->findChild<QLabel*>(QStringLiteral("gameSetupHeaderLabel"));
    auto* savedBody = savedDialog->findChild<QPlainTextEdit*>(QStringLiteral("gameSetupReportView"));
    QVERIFY(savedHeader != nullptr);
    QVERIFY(savedBody != nullptr);
    QCOMPARE(savedHeader->textFormat(), Qt::RichText);
    QVERIFY(savedHeader->text().contains(classic::gui::scanRunSeverityColor(classic::scanner::ScanRunDisplaySeverity::Success)));
    QVERIFY(savedHeader->text().contains(saved.headline));
    QVERIFY(savedHeader->text().contains(QStringLiteral("Checks: 1 total (1 passed, 0 warnings, 0 failed)")));
    QVERIFY(savedHeader->text().contains(QStringLiteral("Saved to: ")));
    QVERIFY(!savedDialog->windowIcon().isNull());
    QCOMPARE(savedBody->toPlainText(), saved.reportBody);
    QVERIFY(savedDialog->findChild<QPushButton*>(QStringLiteral("btnGameSetupOpenFolder")) != nullptr);
    QVERIFY(savedDialog->findChild<QPushButton*>(QStringLiteral("btnGameSetupOpenReport")) != nullptr);
    QVERIFY(savedDialog->findChild<QPushButton*>(QStringLiteral("btnGameSetupClose")) != nullptr);

    GameSetupScanDisplayResult writeFailed;
    writeFailed.severity = QStringLiteral("warning");
    writeFailed.statusLabel = QStringLiteral("ready");
    writeFailed.headline = QStringLiteral("Game Setup scan completed: 1 check — report not saved");
    writeFailed.detailLines = {
        QStringLiteral("Status: ready"),
        QStringLiteral("Checks: 1 total (1 passed, 0 warnings, 0 failed)"),
        QStringLiteral("Could not save report: disk is read-only"),
    };
    writeFailed.reportWritten = false;
    writeFailed.writeError = QStringLiteral("disk is read-only");
    writeFailed.reportBody = QStringLiteral("Game Setup Intake: Fallout4 (ready)\n[passed] game_path: preserved\n");

    auto failedDialog = MainWindow::createGameSetupReportDialog(writeFailed);
    auto* failedHeader = failedDialog->findChild<QLabel*>(QStringLiteral("gameSetupHeaderLabel"));
    auto* failedBody = failedDialog->findChild<QPlainTextEdit*>(QStringLiteral("gameSetupReportView"));
    QVERIFY(failedHeader != nullptr);
    QVERIFY(failedBody != nullptr);
    QVERIFY(failedHeader->text().contains(classic::gui::scanRunSeverityColor(classic::scanner::ScanRunDisplaySeverity::Warning)));
    QVERIFY(failedHeader->text().contains(writeFailed.headline));
    QVERIFY(failedHeader->text().contains(QStringLiteral("Could not save report: disk is read-only")));
    QVERIFY(!failedDialog->windowIcon().isNull());
    QCOMPARE(failedBody->toPlainText(), writeFailed.reportBody);
    QVERIFY(failedDialog->findChild<QPushButton*>(QStringLiteral("btnGameSetupOpenFolder")) == nullptr);
    QVERIFY(failedDialog->findChild<QPushButton*>(QStringLiteral("btnGameSetupOpenReport")) == nullptr);
    QVERIFY(failedDialog->findChild<QPushButton*>(QStringLiteral("btnGameSetupClose")) != nullptr);

    GameSetupScanDisplayResult fatalFailure;
    fatalFailure.severity = QStringLiteral("failure");
    fatalFailure.statusLabel = QStringLiteral("fatal error");
    fatalFailure.headline = QStringLiteral("Game Setup scan failed: background task panicked");
    fatalFailure.detailLines = {QStringLiteral("Status: fatal error")};
    fatalFailure.reportWritten = false;

    auto fatalDialog = MainWindow::createGameSetupReportDialog(fatalFailure);
    auto* fatalHeader = fatalDialog->findChild<QLabel*>(QStringLiteral("gameSetupHeaderLabel"));
    auto* fatalBody = fatalDialog->findChild<QPlainTextEdit*>(QStringLiteral("gameSetupReportView"));
    QVERIFY(fatalHeader != nullptr);
    QVERIFY(fatalBody != nullptr);
    QVERIFY(fatalHeader->text().contains(classic::gui::scanRunSeverityColor(classic::scanner::ScanRunDisplaySeverity::Failure)));
    QVERIFY(fatalHeader->text().contains(fatalFailure.headline));
    QVERIFY(!fatalDialog->windowIcon().isNull());
    QCOMPARE(fatalBody->toPlainText(), QStringLiteral("No report content available."));
}

void GameFilesWorkerTests::controller_reaps_worker_before_emitting_scan_finished_data()
{
    QTest::addColumn<bool>("blockReportWrite");
    QTest::newRow("writable-root") << false;
    QTest::newRow("write-blocked-root") << true;
}

void GameFilesWorkerTests::controller_reaps_worker_before_emitting_scan_finished()
{
    QFETCH(bool, blockReportWrite);

    QTemporaryDir installRoot;
    QVERIFY(installRoot.isValid());
    if (blockReportWrite) {
        QFile blocker(installRoot.filePath(QStringLiteral("Game Setup Reports")));
        QVERIFY(blocker.open(QIODevice::WriteOnly | QIODevice::Truncate));
        QVERIFY(blocker.write("blocker") > 0);
    }

    ThreadManager threadManager;
    GameFilesController controller(&threadManager);

    int finishedCount = 0;
    int errorCount = 0;
    bool runningDuringSignal = true;
    GameSetupScanDisplayResult observedResult;

    connect(&controller, &GameFilesController::scanFinished, this,
            [&](const GameSetupScanDisplayResult& result) {
                ++finishedCount;
                observedResult = result;
                runningDuringSignal = threadManager.isRunning(QStringLiteral("game_files_scan"));
            });
    connect(&controller, &GameFilesController::scanError, this, [&](const QString&) { ++errorCount; });

    controller.startScan(installRoot.path());

    QTRY_COMPARE_WITH_TIMEOUT(finishedCount, 1, 15000);
    QCOMPARE(errorCount, 0);
    QCOMPARE(observedResult.reportWritten, !blockReportWrite);
    QVERIFY2(!runningDuringSignal,
             "ThreadManager::isRunning(\"game_files_scan\") must be false when scanFinished reaches listeners");
    QVERIFY(!threadManager.isRunning(QStringLiteral("game_files_scan")));
}

#include "test_suite_registry.h"
CLASSIC_GUI_REGISTER_QT_TEST("classic-gui-test-gamefilesworker", GameFilesWorkerTests)
#include "test_gamefilesworker.moc"
