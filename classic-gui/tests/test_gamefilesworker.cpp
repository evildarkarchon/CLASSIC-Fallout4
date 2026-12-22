#include "workers/gamefilesworker.h"

#include <QDir>
#include <QDirIterator>
#include <QFile>
#include <QFileInfo>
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
    QString renderedOutput;
    bool requiresAttention = false;
    uint32_t totalChecks = 0;
    bool reportWritten = false;
    QString emittedReportPath;
    QString reportFilename;
    QString writeError;
    QString workerError;

    connect(&worker, &GameFilesWorker::finished, this,
            [&](const QString& output, bool attention, uint32_t checks, bool written, const QString& path,
                const QString& filename, const QString& err) {
                ++finishedCount;
                renderedOutput = output;
                requiresAttention = attention;
                totalChecks = checks;
                reportWritten = written;
                emittedReportPath = path;
                reportFilename = filename;
                writeError = err;
            });
    connect(&worker, &GameFilesWorker::error, this, [&](const QString& message) {
        ++errorCount;
        workerError = message;
    });

    worker.doScan(installRoot.path());

    QVERIFY2(errorCount == 0, qPrintable(QStringLiteral("Unexpected worker error: %1").arg(workerError)));
    QCOMPARE(finishedCount, 1);
    QVERIFY2(reportWritten, qPrintable(QStringLiteral("Report write failed: %1").arg(writeError)));
    QVERIFY(writeError.isEmpty());
    QVERIFY(requiresAttention);
    QCOMPARE(totalChecks, 13u);
    QVERIFY(reportFilename.startsWith(QStringLiteral("GameFiles-")));
    QVERIFY(reportFilename.endsWith(QStringLiteral(".md")));
    QVERIFY(!reportFilename.endsWith(QStringLiteral("-AUTOSCAN.md")));
    QVERIFY(!reportFilename.contains(QLatin1Char('_')));

    const QString reportPath =
        QDir(installRoot.filePath(QStringLiteral("Game Setup Reports"))).filePath(reportFilename);
    QCOMPARE(QDir::cleanPath(emittedReportPath), QDir::cleanPath(reportPath));
    QFile reportFile(reportPath);
    QVERIFY(reportFile.open(QIODevice::ReadOnly | QIODevice::Text));
    const QString reportMarkdown = QString::fromUtf8(reportFile.readAll());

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
        QVERIFY2(renderedOutput.contains(expected),
                 qPrintable(QStringLiteral("Expected %1 in worker output:\n%2").arg(expected, renderedOutput)));
        QVERIFY2(reportMarkdown.contains(expected),
                 qPrintable(QStringLiteral("Expected %1 in saved report:\n%2").arg(expected, reportMarkdown)));
    }

    for (const QString& omitted : {
             QStringLiteral("valid_1024x512.dds"),
             QStringLiteral("valid_1024x1024_dx10.dds"),
             QStringLiteral("valid_1024x1024.dds"),
             QStringLiteral("FixtureMod - Main.ba2"),
         }) {
        QVERIFY2(!renderedOutput.contains(omitted),
                 qPrintable(QStringLiteral("Unexpected compliant/GNRL entry %1 in worker output").arg(omitted)));
        QVERIFY2(!reportMarkdown.contains(omitted),
                 qPrintable(QStringLiteral("Unexpected compliant/GNRL entry %1 in saved report").arg(omitted)));
    }
}

#include "test_suite_registry.h"
CLASSIC_GUI_REGISTER_QT_TEST("classic-gui-test-gamefilesworker", GameFilesWorkerTests)
#include "test_gamefilesworker.moc"
