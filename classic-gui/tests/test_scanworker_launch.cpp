#include <QDir>
#include <QFile>
#include <QRegularExpression>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QtTest/QtTest>

#include "workers/scanworker.h"

/// Behaviour of `ScanWorker` launching real runs through Crash Log Scan Launch.
///
/// What a launch builds is Rust's and is pinned by the `crash-log-scan-launch` conformance family
/// and the GUI's `gui.scan-launch` consumer obligation. These cases cover only what the worker does
/// with it: where a button-press scan looks, that FCX Mode never refuses before the run, and that
/// launch diagnostics reach the user.
class ScanWorkerLaunchTests : public QObject {
    Q_OBJECT

private slots:
    /// Verifies a Standard scan finds Crash Logs under the Installation Root, not the executable folder.
    void standard_scan_discovers_crash_logs_under_the_installation_root();
    /// Verifies FCX Mode with unusable saved folders runs and carries a Crash Log Scan Setup Result.
    void fcx_scan_with_missing_setup_folders_runs_and_reports_the_setup_result();
    /// Verifies launch diagnostics are published as a warning while the run goes ahead.
    void launch_diagnostics_are_published_as_a_warning();
    /// Verifies Targeted discovery rejections emit rich-text clickable links while live progress stays compact.
    void targeted_rejections_emit_rich_text_links_while_progress_stays_compact();
    /// Verifies ScanWorker forwards bridge-computed monotonic progress through intermediate phases to completion.
    void live_scan_streams_bridge_computed_monotonic_progress();

private:
    /// Stages YAML Data and one Crash Log in `<root>/Crash Logs`, returning false on any I/O failure.
    static bool stageInstallation(const QTemporaryDir& root);
    /// Writes `document` as the root's User Settings, returning false on any I/O failure.
    static bool writeSettings(const QTemporaryDir& root, const QByteArray& document);
    /// Returns the saved-settings line naming `path` as the documents folder.
    static QByteArray documentsFolderLine(const QString& path);
};

bool ScanWorkerLaunchTests::stageInstallation(const QTemporaryDir& root)
{
    const QDir fixture(QStringLiteral(QT_TESTCASE_SOURCEDIR "/../../tests/fixtures/crash_log_scan_run"));
    const QString databases = root.filePath(QStringLiteral("CLASSIC Data/databases"));
    const QString crashLogs = root.filePath(QStringLiteral("Crash Logs"));
    return QDir().mkpath(databases) && QDir().mkpath(crashLogs) &&
           QFile::copy(fixture.filePath(QStringLiteral("CLASSIC Data/databases/CLASSIC Main.yaml")),
                       QDir(databases).filePath(QStringLiteral("CLASSIC Main.yaml"))) &&
           QFile::copy(fixture.filePath(QStringLiteral("CLASSIC Data/databases/CLASSIC Fallout4.yaml")),
                       QDir(databases).filePath(QStringLiteral("CLASSIC Fallout4.yaml"))) &&
           QFile::copy(fixture.filePath(QStringLiteral("valid-crash.log")),
                       QDir(crashLogs).filePath(QStringLiteral("crash-launch.log")));
}

bool ScanWorkerLaunchTests::writeSettings(const QTemporaryDir& root, const QByteArray& document)
{
    QFile file(root.filePath(QStringLiteral("CLASSIC Settings.yaml")));
    return file.open(QIODevice::WriteOnly | QIODevice::Truncate) && file.write(document) == document.size();
}

QByteArray ScanWorkerLaunchTests::documentsFolderLine(const QString& path)
{
    return QByteArray("  Documents Folder Path: '") + path.toUtf8() + QByteArray("'\n");
}

void ScanWorkerLaunchTests::standard_scan_discovers_crash_logs_under_the_installation_root()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    QVERIFY(stageInstallation(root));
    // Without a saved documents folder, Standard discovery would also collect this machine's real
    // XSE crash logs; an empty one keeps the run to the Crash Log staged here.
    const QString documents = root.filePath(QStringLiteral("Documents"));
    QVERIFY(QDir().mkpath(documents));
    QVERIFY(writeSettings(root, QByteArray("schema_version: \"1.0\"\nCLASSIC_Settings:\n  Managed Game: Fallout 4\n") +
                                    documentsFolderLine(documents)));

    ScanWorker worker;
    QSignalSpy discoverySpy(&worker, &ScanWorker::discoveryCompleted);
    QSignalSpy finishedSpy(&worker, &ScanWorker::finished);
    QSignalSpy errorSpy(&worker, &ScanWorker::error);

    worker.doScan(root.path(), {});

    QCOMPARE(errorSpy.count(), 0);
    QCOMPARE(discoverySpy.count(), 1);
    QCOMPARE(discoverySpy.at(0).at(0).toInt(), 1);
    const QStringList reportDirectories = discoverySpy.at(0).at(2).toStringList();
    QCOMPARE(reportDirectories.size(), 1);
    QCOMPARE(QDir::cleanPath(reportDirectories.at(0)).toLower(),
             QDir::cleanPath(root.filePath(QStringLiteral("Crash Logs"))).toLower());
    QCOMPARE(finishedSpy.count(), 1);
}

void ScanWorkerLaunchTests::fcx_scan_with_missing_setup_folders_runs_and_reports_the_setup_result()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    QVERIFY(stageInstallation(root));
    // Neither saved folder is a usable setup: the documents folder is absent and the game folder
    // holds no game. The GUI used to refuse to start here; now the scan runs and Rust's FCX setup
    // validation reports on them in the run's Crash Log Scan Setup Result.
    //
    // The game folder exists on purpose. When setup validation finds no game on the host (a CI
    // runner), Rust scans the saved game folder for configuration issues, and a folder that does
    // not exist ends the run as a typed Intake failure with no setup result at all — the contract
    // pinned by `fcx_configuration_scan_failure_is_a_typed_intake_error`.
    const QString emptyGameFolder = root.filePath(QStringLiteral("Not A Game Install"));
    QVERIFY(QDir().mkpath(emptyGameFolder));
    const QByteArray settings = QByteArray("schema_version: \"1.0\"\n"
                                           "CLASSIC_Settings:\n"
                                           "  Managed Game: Fallout 4\n"
                                           "  FCX Mode: true\n"
                                           "  Game Folder Path: '") +
                                emptyGameFolder.toUtf8() + QByteArray("'\n") +
                                documentsFolderLine(root.filePath(QStringLiteral("Missing Documents")));
    QVERIFY(writeSettings(root, settings));

    ScanWorker worker;
    QSignalSpy discoverySpy(&worker, &ScanWorker::discoveryCompleted);
    QSignalSpy errorSpy(&worker, &ScanWorker::error);
    QSignalSpy finishedSpy(&worker, &ScanWorker::finished);
    // The worker logs every run's Crash Log Scan Setup Result. Requiring that line proves the run
    // carried one, whatever it concluded: setup validation may still find the game through
    // platform discovery on a machine that has it installed, so whether it ends `SetupFailed`
    // (shown in the error dialog, setup block included) or completes depends on the machine.
    QTest::ignoreMessage(QtInfoMsg, QRegularExpression(QStringLiteral("^FCX setup: ")));

    worker.doScan(root.path(), {});

    QCOMPARE(discoverySpy.count(), 1);
    QCOMPARE(finishedSpy.count() + errorSpy.count(), 1);
    if (errorSpy.count() == 1) {
        QVERIFY2(errorSpy.at(0).at(0).toString().contains(QStringLiteral("FCX setup:")),
                 qPrintable(errorSpy.at(0).at(0).toString()));
    }
}

void ScanWorkerLaunchTests::launch_diagnostics_are_published_as_a_warning()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    QVERIFY(stageInstallation(root));
    QVERIFY(writeSettings(root, QByteArray("schema_version: \"1.0\"\nCLASSIC_Settings:\n  Broken: [one, two\n")));

    ScanWorker worker;
    QSignalSpy warningSpy(&worker, &ScanWorker::launchWarning);
    QSignalSpy finishedSpy(&worker, &ScanWorker::finished);

    // Targeted, so the run touches only the staged Crash Log and never this machine's own.
    worker.doScan(root.path(), {root.filePath(QStringLiteral("Crash Logs/crash-launch.log"))});

    QCOMPARE(warningSpy.count(), 1);
    QVERIFY(!warningSpy.at(0).at(0).toString().isEmpty());
    // A degraded document still launches from defaults, so the run itself goes ahead.
    QCOMPARE(finishedSpy.count(), 1);
}

void ScanWorkerLaunchTests::targeted_rejections_emit_rich_text_links_while_progress_stays_compact()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    QVERIFY(stageInstallation(root));

    const QString validLog = root.filePath(QStringLiteral("Crash Logs/crash-launch.log"));
    // Targeted discovery rejects missing paths with "path does not exist".
    const QString rejectedPath = root.filePath(QStringLiteral("missing-crash-log.log"));

    ScanWorker worker;
    QSignalSpy discoverySpy(&worker, &ScanWorker::discoveryCompleted);
    QSignalSpy progressSpy(&worker, &ScanWorker::progress);
    QSignalSpy finishedSpy(&worker, &ScanWorker::finished);
    QSignalSpy errorSpy(&worker, &ScanWorker::error);

    worker.doScan(root.path(), {validLog, rejectedPath});

    QCOMPARE(errorSpy.count(), 0);
    QCOMPARE(discoverySpy.count(), 1);
    QCOMPARE(discoverySpy.at(0).at(0).toInt(), 1);

    const QString rejectionWarning = discoverySpy.at(0).at(1).toString();
    QVERIFY2(rejectionWarning.contains(QStringLiteral("Rejected")), qPrintable(rejectionWarning));
    QVERIFY2(rejectionWarning.contains(QStringLiteral("<a href=\"file:")), qPrintable(rejectionWarning));
    QVERIFY2(rejectionWarning.contains(QStringLiteral("missing-crash-log.log")), qPrintable(rejectionWarning));
    QVERIFY2(rejectionWarning.contains(QStringLiteral("path does not exist")), qPrintable(rejectionWarning));
    QVERIFY2(!rejectionWarning.contains(QStringLiteral("Ignored")), qPrintable(rejectionWarning));

    QVERIFY(!progressSpy.isEmpty());
    const QString discoveryStatus = progressSpy.at(0).at(1).toString();
    QVERIFY2(discoveryStatus.contains(QStringLiteral("Discovered")), qPrintable(discoveryStatus));
    QVERIFY2(discoveryStatus.contains(QStringLiteral("Rejected")), qPrintable(discoveryStatus));
    QVERIFY2(!discoveryStatus.contains(QStringLiteral("missing-crash-log.log")), qPrintable(discoveryStatus));
    QVERIFY2(!discoveryStatus.contains(QStringLiteral("<a href=")), qPrintable(discoveryStatus));
    QCOMPARE(finishedSpy.count(), 1);
}

void ScanWorkerLaunchTests::live_scan_streams_bridge_computed_monotonic_progress()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    QVERIFY(stageInstallation(root));

    const QString firstLog = root.filePath(QStringLiteral("Crash Logs/crash-launch.log"));
    const QString secondLog = root.filePath(QStringLiteral("Crash Logs/crash-launch-second.log"));
    QVERIFY(QFile::copy(firstLog, secondLog));

    ScanWorker worker;
    QSignalSpy discoverySpy(&worker, &ScanWorker::discoveryCompleted);
    QSignalSpy concurrencySpy(&worker, &ScanWorker::effectiveConcurrencySelected);
    QSignalSpy progressSpy(&worker, &ScanWorker::progress);
    QSignalSpy detailedSpy(&worker, &ScanWorker::progressDetailed);
    QSignalSpy finishedSpy(&worker, &ScanWorker::finished);
    QSignalSpy errorSpy(&worker, &ScanWorker::error);

    worker.doScan(root.path(), {firstLog, secondLog});

    QCOMPARE(errorSpy.count(), 0);
    QCOMPARE(discoverySpy.count(), 1);
    QCOMPARE(discoverySpy.at(0).at(0).toInt(), 2);
    QCOMPARE(concurrencySpy.count(), 1);
    QVERIFY(concurrencySpy.at(0).at(0).toInt() >= 1);
    QCOMPARE(progressSpy.count(), detailedSpy.count());
    QVERIFY(!progressSpy.isEmpty());

    float previous = -1.0F;
    bool sawIntermediate = false;
    for (int i = 0; i < progressSpy.count(); ++i) {
        const float percent = progressSpy.at(i).at(0).toFloat();
        const float detailedPercent = detailedSpy.at(i).at(0).toFloat();
        QCOMPARE(detailedPercent, percent);
        QVERIFY2(percent >= previous && percent >= 0.0F && percent <= 100.0F,
                 qPrintable(QStringLiteral("Non-monotonic bridge progress: %1 after %2").arg(percent).arg(previous)));
        if (percent > 0.0F && percent < 100.0F) {
            sawIntermediate = true;
        }
        previous = percent;
    }

    QCOMPARE(progressSpy.first().at(0).toFloat(), 0.0F);
    QVERIFY2(sawIntermediate, "Bridge-computed progress should emit intermediate phase updates between 0% and 100%");
    QCOMPARE(progressSpy.last().at(0).toFloat(), 100.0F);
    QCOMPARE(finishedSpy.count(), 1);
}

QTEST_MAIN(ScanWorkerLaunchTests)
#include "test_scanworker_launch.moc"
