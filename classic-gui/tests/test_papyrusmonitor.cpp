#include "app/mainwindow.h"
#include "app/papyrusdialog.h"
#include "core/signalhub.h"
#include "workers/papyrusworker.h"

#include <QApplication>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QLabel>
#include <QMessageBox>
#include <QProgressBar>
#include <QPushButton>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QTimer>
#include <QtTest/QtTest>

namespace {

void writeFileBytes(const QString& path, const QByteArray& bytes)
{
    QVERIFY(QDir().mkpath(QFileInfo(path).absolutePath()));
    QFile file(path);
    QVERIFY2(file.open(QIODevice::WriteOnly | QIODevice::Truncate),
             qPrintable(QStringLiteral("Failed to write %1").arg(path)));
    QCOMPARE(file.write(bytes), bytes.size());
    file.flush();
    file.close();
}

void appendFileBytes(const QString& path, const QByteArray& bytes)
{
    QFile file(path);
    QVERIFY2(file.open(QIODevice::WriteOnly | QIODevice::Append),
             qPrintable(QStringLiteral("Failed to append %1").arg(path)));
    QCOMPARE(file.write(bytes), bytes.size());
    file.flush();
    file.close();
}

void writeSettingsYaml(const QString& installRoot, const QString& documentsRoot, const QString& papyrusLogPath)
{
    QVERIFY(QDir().mkpath(QDir(installRoot).filePath(QStringLiteral("CLASSIC Data"))));
    QString yaml = QStringLiteral("schema_version: \"1.0\"\n"
                                  "CLASSIC_Settings:\n"
                                  "  Update Check: false\n"
                                  "  Managed Game: Fallout4\n");
    if (documentsRoot.isEmpty()) {
        yaml += QStringLiteral("  Documents Folder Path: null\n");
    } else {
        yaml += QStringLiteral("  Documents Folder Path: '%1'\n").arg(documentsRoot);
    }
    if (papyrusLogPath.isEmpty()) {
        yaml += QStringLiteral("  Papyrus Log Path: null\n");
    } else {
        yaml += QStringLiteral("  Papyrus Log Path: '%1'\n").arg(papyrusLogPath);
    }

    writeFileBytes(QDir(installRoot).filePath(QStringLiteral("CLASSIC Settings.yaml")), yaml.toUtf8());
}

QString labelText(QWidget* parent, const QString& objectName)
{
    auto* label = parent->findChild<QLabel*>(objectName);
    return label ? label->text() : QString();
}

QString statusText(QWidget* dialog)
{
    return labelText(dialog, QStringLiteral("lblPapyrusStatus"));
}

} // namespace

class PapyrusMonitorTests : public QObject {
    Q_OBJECT

private slots:
    void worker_runs_immediate_initial_poll_and_tracks_lifecycle_and_rekey();
    void worker_keeps_polling_alive_across_non_fatal_read_error_and_recovers();
    void mainwindow_warns_when_unconfigured_mentioning_documents_and_papyrus_settings();
    void mainwindow_drives_dialog_across_documents_fallback_lifecycle_and_non_fatal_error();
    void mainwindow_rekeys_and_stops_on_signal_hub_settings_changed();
};

void PapyrusMonitorTests::worker_runs_immediate_initial_poll_and_tracks_lifecycle_and_rekey()
{
    QTemporaryDir temp;
    QVERIFY(temp.isValid());
    const QString logPath = temp.filePath(QStringLiteral("Papyrus.0.log"));
    const QString secondLogPath = temp.filePath(QStringLiteral("Other/Papyrus.0.log"));

    {
        QCOMPARE(PapyrusWorker::kDefaultPollIntervalMs, 1000);
        PapyrusWorker defaultWorker;
        defaultWorker.start(logPath);
        auto* defaultTimer = defaultWorker.findChild<QTimer*>();
        QVERIFY(defaultTimer != nullptr);
        QCOMPARE(defaultTimer->interval(), 1000);
        defaultWorker.stop();
    }

    PapyrusWorker worker(nullptr, 35);
    QSignalSpy waitingSpy(&worker, &PapyrusWorker::waitingForLog);
    QSignalSpy activeSpy(&worker, &PapyrusWorker::monitoringActive);
    QSignalSpy statsSpy(&worker, &PapyrusWorker::statsUpdated);
    QSignalSpy rotatedSpy(&worker, &PapyrusWorker::logRotated);
    QSignalSpy errorSpy(&worker, &PapyrusWorker::monitoringError);

    // Immediate initial poll fires synchronously inside start() before any timer tick.
    worker.start(logPath);
    QCOMPARE(waitingSpy.count(), 1);
    QCOMPARE(waitingSpy.at(0).at(0).toString(), logPath);
    QCOMPARE(errorSpy.count(), 0);

    // Creating the file after waiting attaches and reads from byte 0.
    writeFileBytes(logPath,
                   QByteArrayLiteral("[01/01/2026] Dumping Stacks\n"
                                     "[01/01/2026] warning: script lag\n"));
    QTRY_COMPARE_WITH_TIMEOUT(activeSpy.count(), 1, 2000);
    QCOMPARE(statsSpy.count(), 1);
    {
        const auto stats = statsSpy.last().at(0).value<PapyrusMonitorStats>();
        QCOMPARE(stats.dumps, 1u);
        QCOMPARE(stats.warnings, 1u);
        QCOMPARE(stats.linesProcessed, 2u);
    }

    // Appending complete lines emits Updated.
    appendFileBytes(logPath,
                    QByteArrayLiteral("[01/01/2026] Dumping Stack\n"
                                      "[01/01/2026] error: stack overflow\n"));
    QTRY_COMPARE_WITH_TIMEOUT(statsSpy.count(), 2, 2000);
    QCOMPARE(activeSpy.count(), 2);
    {
        const auto stats = statsSpy.last().at(0).value<PapyrusMonitorStats>();
        QCOMPARE(stats.dumps, 1u);
        QCOMPARE(stats.stacks, 1u);
        QCOMPARE(stats.warnings, 1u);
        QCOMPARE(stats.errors, 1u);
        QCOMPARE(stats.linesProcessed, 4u);
        QCOMPARE(stats.dumpsStacksRatio, 1.0);
    }

    // Shrinking the log emits Rotated with reset counters.
    writeFileBytes(logPath, QByteArrayLiteral("[01/01/2026] error: rotated\n"));
    QTRY_COMPARE_WITH_TIMEOUT(rotatedSpy.count(), 1, 2000);
    {
        const auto stats = statsSpy.last().at(0).value<PapyrusMonitorStats>();
        QCOMPARE(stats.dumps, 0u);
        QCOMPARE(stats.stacks, 0u);
        QCOMPARE(stats.warnings, 0u);
        QCOMPARE(stats.errors, 1u);
        QCOMPARE(stats.linesProcessed, 1u);
    }

    // Deleting the file transitions back to Waiting.
    QVERIFY(QFile::remove(logPath));
    QTRY_COMPARE_WITH_TIMEOUT(waitingSpy.count(), 2, 2000);

    // Re-keying directly onto a second path resets state and polls the new target immediately.
    worker.start(secondLogPath);
    QCOMPARE(waitingSpy.count(), 3);
    QCOMPARE(waitingSpy.last().at(0).toString(), secondLogPath);

    writeFileBytes(secondLogPath, QByteArrayLiteral("[01/01/2026] warning: second\n"));
    QTRY_COMPARE_WITH_TIMEOUT(activeSpy.count(), 3, 2000);
    QCOMPARE(activeSpy.last().at(0).toString(), secondLogPath);
    {
        const auto stats = statsSpy.last().at(0).value<PapyrusMonitorStats>();
        QCOMPARE(stats.warnings, 1u);
        QCOMPARE(stats.linesProcessed, 1u);
    }
    QCOMPARE(errorSpy.count(), 0);
    // Deliberately let ~PapyrusWorker() destroy the active RAII monitor handle cleanly.
}

void PapyrusMonitorTests::worker_keeps_polling_alive_across_non_fatal_read_error_and_recovers()
{
    QTemporaryDir temp;
    QVERIFY(temp.isValid());
    const QString targetPath = temp.filePath(QStringLiteral("Papyrus.0.log"));
    // Pointing at a directory triggers a deterministic non-NotFound ReadError.
    QVERIFY(QDir().mkpath(targetPath));

    PapyrusWorker worker(nullptr, 35);
    QSignalSpy errorSpy(&worker, &PapyrusWorker::monitoringError);
    QSignalSpy activeSpy(&worker, &PapyrusWorker::monitoringActive);
    QSignalSpy statsSpy(&worker, &PapyrusWorker::statsUpdated);

    worker.start(targetPath);
    QCOMPARE(errorSpy.count(), 1);
    QVERIFY(!errorSpy.at(0).at(0).toString().isEmpty());

    // Polling stays alive across ReadError and continues emitting on subsequent ticks.
    QTRY_VERIFY_WITH_TIMEOUT(errorSpy.count() >= 2, 2000);

    // Replacing the unreadable directory with a real file recovers automatically.
    QVERIFY(QDir(targetPath).removeRecursively());
    writeFileBytes(targetPath, QByteArrayLiteral("[01/01/2026] error: recovered\n"));
    QTRY_COMPARE_WITH_TIMEOUT(activeSpy.count(), 1, 2000);
    QCOMPARE(statsSpy.count(), 1);

    // Appending a new line after attach proves continued live tailing after recovery.
    appendFileBytes(targetPath, QByteArrayLiteral("[01/01/2026] warning: post-recovery\n"));
    QTRY_COMPARE_WITH_TIMEOUT(statsSpy.count(), 2, 2000);
    {
        const auto stats = statsSpy.last().at(0).value<PapyrusMonitorStats>();
        QCOMPARE(stats.warnings, 1u);
        QCOMPARE(stats.linesProcessed, 1u);
    }

    worker.stop();
}

void PapyrusMonitorTests::mainwindow_warns_when_unconfigured_mentioning_documents_and_papyrus_settings()
{
    QTemporaryDir installRoot;
    QVERIFY(installRoot.isValid());
    writeSettingsYaml(installRoot.path(), QString(), QString());

    MainWindow window(nullptr, installRoot.path(), false);
    auto* toggleButton = window.findChild<QPushButton*>(QStringLiteral("btnPapyrusMonitor"));
    QVERIFY(toggleButton != nullptr);

    bool warningShown = false;
    QString warningText;
    QTimer::singleShot(0, [&]() {
        for (QWidget* widget : QApplication::topLevelWidgets()) {
            if (auto* box = qobject_cast<QMessageBox*>(widget)) {
                warningShown = true;
                warningText = box->text();
                box->accept();
                return;
            }
        }
    });

    QTest::mouseClick(toggleButton, Qt::LeftButton);

    QVERIFY2(warningShown, "Expected pre-open warning QMessageBox when neither path is configured");
    QVERIFY2(warningText.contains(QStringLiteral("Documents Folder")),
             qPrintable(QStringLiteral("Warning must mention Documents Folder: %1").arg(warningText)));
    QVERIFY2(warningText.contains(QStringLiteral("Papyrus Log Path")),
             qPrintable(QStringLiteral("Warning must mention Papyrus Log Path: %1").arg(warningText)));
    QVERIFY(!toggleButton->isChecked());
    QCOMPARE(window.findChild<PapyrusDialog*>(), nullptr);
}

void PapyrusMonitorTests::mainwindow_drives_dialog_across_documents_fallback_lifecycle_and_non_fatal_error()
{
    QTemporaryDir installRoot;
    QTemporaryDir docsRoot;
    QVERIFY(installRoot.isValid());
    QVERIFY(docsRoot.isValid());

    // Configure ONLY Documents Folder Path (no explicit Papyrus Log Path).
    writeSettingsYaml(installRoot.path(), docsRoot.path(), QString());
    const QString expectedLogPath = QDir(docsRoot.path()).filePath(QStringLiteral("Logs/Script/Papyrus.0.log"));

    MainWindow window(nullptr, installRoot.path(), false);
    window.setPapyrusPollIntervalMs(35);

    auto* toggleButton = window.findChild<QPushButton*>(QStringLiteral("btnPapyrusMonitor"));
    QVERIFY(toggleButton != nullptr);
    QTest::mouseClick(toggleButton, Qt::LeftButton);

    QVERIFY(toggleButton->isChecked());
    QCOMPARE(toggleButton->text(), QStringLiteral("STOP PAPYRUS MONITORING"));
    auto* dialog = window.findChild<PapyrusDialog*>();
    QVERIFY(dialog != nullptr);

    // Waiting state displays expected fallback path before the file exists.
    QTRY_VERIFY_WITH_TIMEOUT(statusText(dialog).contains(QStringLiteral("Waiting for Papyrus.0.log")), 2000);
    QVERIFY(QDir::fromNativeSeparators(statusText(dialog))
                .contains(QDir::fromNativeSeparators(expectedLogPath)));

    // Create the log -> Waiting -> Attached (live Monitoring).
    writeFileBytes(expectedLogPath,
                   QByteArrayLiteral("[01/01/2026] Dumping Stacks\n"
                                     "[01/01/2026] error: first failure\n"));
    QTRY_VERIFY_WITH_TIMEOUT(statusText(dialog).contains(QStringLiteral("Monitoring Papyrus.0.log")), 2000);
    QCOMPARE(labelText(dialog, QStringLiteral("lblPapyrusDumps")), QStringLiteral("1"));
    QCOMPARE(labelText(dialog, QStringLiteral("lblPapyrusErrors")), QStringLiteral("1"));
    QCOMPARE(labelText(dialog, QStringLiteral("lblPapyrusLinesProcessed")), QStringLiteral("2"));

    // Append -> Updated.
    appendFileBytes(expectedLogPath, QByteArrayLiteral("[01/01/2026] warning: second line\n"));
    QTRY_COMPARE_WITH_TIMEOUT(labelText(dialog, QStringLiteral("lblPapyrusLinesProcessed")), QStringLiteral("3"), 2000);
    QCOMPARE(labelText(dialog, QStringLiteral("lblPapyrusWarnings")), QStringLiteral("1"));

    // Shrink -> Rotated notice + reset counters.
    writeFileBytes(expectedLogPath, QByteArrayLiteral("[01/01/2026] warning: after rotation\n"));
    QTRY_VERIFY_WITH_TIMEOUT(
        statusText(dialog).contains(QStringLiteral("Log rotated \u2014 counters reset")), 2000);
    QCOMPARE(labelText(dialog, QStringLiteral("lblPapyrusDumps")), QStringLiteral("0"));
    QCOMPARE(labelText(dialog, QStringLiteral("lblPapyrusErrors")), QStringLiteral("0"));
    QCOMPARE(labelText(dialog, QStringLiteral("lblPapyrusWarnings")), QStringLiteral("1"));
    QCOMPARE(labelText(dialog, QStringLiteral("lblPapyrusLinesProcessed")), QStringLiteral("1"));

    // Delete file -> Monitoring -> Waiting resets displayed counters to 0.
    QVERIFY(QFile::remove(expectedLogPath));
    QTRY_VERIFY_WITH_TIMEOUT(statusText(dialog).contains(QStringLiteral("Waiting for Papyrus.0.log")), 2000);
    QCOMPARE(labelText(dialog, QStringLiteral("lblPapyrusWarnings")), QStringLiteral("0"));
    QCOMPARE(labelText(dialog, QStringLiteral("lblPapyrusLinesProcessed")), QStringLiteral("0"));

    // Non-fatal ReadError updates status without stopping monitoring or closing the dialog.
    QVERIFY(QDir().mkpath(expectedLogPath));
    QTRY_VERIFY_WITH_TIMEOUT(statusText(dialog).contains(QStringLiteral("Monitoring error:")), 2000);
    QVERIFY(toggleButton->isChecked());
    QVERIFY(dialog->isVisible());

    // Recover from ReadError -> dialog returns to live Monitoring automatically.
    // Because the monitor was in Waiting before the directory replaced the file, attaching reads
    // the recreated file from byte 0 (1 error), then the subsequent append brings errors to 2.
    QVERIFY(QDir(expectedLogPath).removeRecursively());
    writeFileBytes(expectedLogPath, QByteArrayLiteral("[01/01/2026] error: recovered\n"));
    QTRY_VERIFY_WITH_TIMEOUT(statusText(dialog).contains(QStringLiteral("Monitoring Papyrus.0.log")), 2000);
    QCOMPARE(labelText(dialog, QStringLiteral("lblPapyrusErrors")), QStringLiteral("1"));
    appendFileBytes(expectedLogPath, QByteArrayLiteral("[01/01/2026] error: after-recovery\n"));
    QTRY_COMPARE_WITH_TIMEOUT(labelText(dialog, QStringLiteral("lblPapyrusErrors")), QStringLiteral("2"), 2000);

    // Stop cleanly via toggle button.
    QTest::mouseClick(toggleButton, Qt::LeftButton);
    QVERIFY(!toggleButton->isChecked());
    QCOMPARE(toggleButton->text(), QStringLiteral("START PAPYRUS MONITORING"));
}

void PapyrusMonitorTests::mainwindow_rekeys_and_stops_on_signal_hub_settings_changed()
{
    QTemporaryDir installRoot;
    QTemporaryDir docsRoot;
    QTemporaryDir overrideRoot;
    QVERIFY(installRoot.isValid());
    QVERIFY(docsRoot.isValid());
    QVERIFY(overrideRoot.isValid());

    writeSettingsYaml(installRoot.path(), docsRoot.path(), QString());
    const QString logPathA = QDir(docsRoot.path()).filePath(QStringLiteral("Logs/Script/Papyrus.0.log"));
    const QString logPathB = QDir(overrideRoot.path()).filePath(QStringLiteral("Papyrus.0.log"));

    MainWindow window(nullptr, installRoot.path(), false);
    window.setPapyrusPollIntervalMs(35);

    auto* toggleButton = window.findChild<QPushButton*>(QStringLiteral("btnPapyrusMonitor"));
    auto* progressBar = window.findChild<QProgressBar*>();
    QVERIFY(toggleButton != nullptr);
    QVERIFY(progressBar != nullptr);

    QTest::mouseClick(toggleButton, Qt::LeftButton);
    auto* dialog = window.findChild<PapyrusDialog*>();
    QVERIFY(dialog != nullptr);

    // Establish non-zero counters on path A.
    QTRY_VERIFY_WITH_TIMEOUT(statusText(dialog).contains(QStringLiteral("Waiting for Papyrus.0.log")), 2000);
    writeFileBytes(logPathA, QByteArrayLiteral("[01/01/2026] Dumping Stacks\n[01/01/2026] error: path-a\n"));
    QTRY_COMPARE_WITH_TIMEOUT(labelText(dialog, QStringLiteral("lblPapyrusDumps")), QStringLiteral("1"), 2000);
    QCOMPARE(labelText(dialog, QStringLiteral("lblPapyrusErrors")), QStringLiteral("1"));

    // Emitting settingsChanged when resolved path did NOT change must be idempotent (preserve counters).
    emit SignalHub::instance().settingsChanged();
    QCoreApplication::processEvents();
    QCOMPARE(labelText(dialog, QStringLiteral("lblPapyrusDumps")), QStringLiteral("1"));
    QCOMPARE(labelText(dialog, QStringLiteral("lblPapyrusErrors")), QStringLiteral("1"));

    // Change resolved path to explicit Papyrus Log Path B and emit settingsChanged twice
    // (mirroring MainWindow::onShowSettings). Counters reset and monitor re-keys cleanly onto B.
    writeSettingsYaml(installRoot.path(), docsRoot.path(), logPathB);
    emit SignalHub::instance().settingsChanged();
    emit SignalHub::instance().settingsChanged();

    QTRY_VERIFY_WITH_TIMEOUT(statusText(dialog).contains(QStringLiteral("Waiting for Papyrus.0.log")), 2000);
    QVERIFY(QDir::fromNativeSeparators(statusText(dialog)).contains(QDir::fromNativeSeparators(logPathB)));
    QCOMPARE(labelText(dialog, QStringLiteral("lblPapyrusDumps")), QStringLiteral("0"));
    QCOMPARE(labelText(dialog, QStringLiteral("lblPapyrusErrors")), QStringLiteral("0"));

    writeFileBytes(logPathB, QByteArrayLiteral("[01/01/2026] warning: path-b\n"));
    QTRY_COMPARE_WITH_TIMEOUT(labelText(dialog, QStringLiteral("lblPapyrusWarnings")), QStringLiteral("1"), 2000);
    QCOMPARE(labelText(dialog, QStringLiteral("lblPapyrusDumps")), QStringLiteral("0"));

    // Clear BOTH Documents Folder Path and Papyrus Log Path -> stops cleanly with status message.
    writeSettingsYaml(installRoot.path(), QString(), QString());
    emit SignalHub::instance().settingsChanged();
    QCoreApplication::processEvents();

    QVERIFY(!toggleButton->isChecked());
    QCOMPARE(toggleButton->text(), QStringLiteral("START PAPYRUS MONITORING"));
    QVERIFY2(progressBar->format().contains(QStringLiteral("not configured")),
             qPrintable(QStringLiteral("Expected stop-on-clear status message, got: %1").arg(progressBar->format())));
}

#include "test_suite_registry.h"
CLASSIC_GUI_REGISTER_QT_TEST("classic-gui-test-papyrusmonitor", PapyrusMonitorTests)
#include "test_papyrusmonitor.moc"
