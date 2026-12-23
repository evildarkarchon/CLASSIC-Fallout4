#include <QDir>
#include <QElapsedTimer>
#include <QFile>
#include <QFileInfo>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QThread>
#include <QtTest/QtTest>

#include "controllers/scancontroller.h"
#include "recoverypromptfixture.h"
#include "workers/scanworker.h"

#include <functional>
#include <optional>

namespace {

using Choice = classic::gui::ScanRunLocalIgnoreRecoveryChoice;

/// Runs one callable on a separate thread and returns its result.
///
/// The recovery prompt is invoked from the scan worker thread while Rust still owns the retained
/// continuation, so the marshalling behavior only exists off the GUI thread.
template <typename Callable> auto runOffGuiThread(Callable callable) -> decltype(callable())
{
    using Result = decltype(callable());
    Result result{};
    QThread worker;
    QObject context;
    context.moveToThread(&worker);
    QObject::connect(&worker, &QThread::started, &context, [&callable, &result, &worker]() {
        result = callable();
        worker.quit();
    });
    worker.start();
    // The GUI thread must keep pumping events; the prompt marshals back into it and blocks.
    while (!worker.wait(10)) {
        QCoreApplication::processEvents(QEventLoop::AllEvents, 10);
    }
    return result;
}

} // namespace

class ScanControllerRecoveryTests : public QObject {
    Q_OBJECT

private slots:
    /// Verifies an unconfigured controller answers with the outcome that mutates nothing.
    void missing_prompt_resolves_to_cancel();
    /// Verifies the configured GUI prompt receives the message and returns its typed decision.
    void configured_prompt_returns_each_typed_decision_data();
    void configured_prompt_returns_each_typed_decision();
    /// Verifies a worker-thread request runs the prompt on the controller's thread and blocks for it.
    void worker_thread_request_is_answered_on_the_gui_thread();
    /// Verifies a destroyed controller cannot strand the worker or authorize a mutation.
    void destroyed_controller_resolves_to_cancel();
    /// Supplies every worker-thread settlement outcome exercised across ScanController's GUI seam.
    void worker_thread_settlement_marshals_prompt_and_settles_all_outcomes_data();
    /// Verifies a paused ScanWorker on a worker thread prompts on the GUI thread and settles cleanly.
    void worker_thread_settlement_marshals_prompt_and_settles_all_outcomes();
};

void ScanControllerRecoveryTests::missing_prompt_resolves_to_cancel()
{
    // SignalHub is a singleton and ThreadManager is only touched by startScan, which these tests do
    // not reach; ScanController null-checks both, so nullptr keeps the cases independent.
    ScanController controller(nullptr, nullptr);

    const auto prompt = controller.makeLocalIgnoreRecoveryPrompt();

    QCOMPARE(prompt(classic::gui::test::recoveryPresentation()), Choice::Cancel);
}

void ScanControllerRecoveryTests::configured_prompt_returns_each_typed_decision_data()
{
    QTest::addColumn<int>("choiceValue");
    QTest::newRow("reset-to-default") << static_cast<int>(Choice::ResetToDefault);
    QTest::newRow("proceed-without-ignore") << static_cast<int>(Choice::ProceedWithoutIgnore);
    QTest::newRow("cancel") << static_cast<int>(Choice::Cancel);
}

void ScanControllerRecoveryTests::configured_prompt_returns_each_typed_decision()
{
    QFETCH(int, choiceValue);

    // SignalHub is a singleton and ThreadManager is only touched by startScan, which these tests do
    // not reach; ScanController null-checks both, so nullptr keeps the cases independent.
    ScanController controller(nullptr, nullptr);

    classic::gui::ScanRunLocalIgnoreRecoveryPresentation seen;
    controller.setLocalIgnoreRecoveryPrompt(
        [&seen, choiceValue](const classic::gui::ScanRunLocalIgnoreRecoveryPresentation& recovery) {
            seen = recovery;
            return static_cast<Choice>(choiceValue);
        });

    const auto prompt = controller.makeLocalIgnoreRecoveryPrompt();
    const auto choice = prompt(classic::gui::test::recoveryPresentation(false));

    QCOMPARE(static_cast<int>(choice), choiceValue);
    QCOMPARE(seen.message, QStringLiteral("Local Ignore YAML Data is malformed."));
    // The controller marshals the run's question; it must not substitute one of its own. Every
    // decision arrives, and the availability on each is the run's answer rather than the
    // controller's.
    QCOMPARE(seen.decisions.size(), 2);
    QVERIFY(seen.decisions[0].available);
    QCOMPARE(seen.decisions[1].decision, classic::scanner::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault);
    QVERIFY(!seen.decisions[1].available);
}

void ScanControllerRecoveryTests::worker_thread_request_is_answered_on_the_gui_thread()
{
    // SignalHub is a singleton and ThreadManager is only touched by startScan, which these tests do
    // not reach; ScanController null-checks both, so nullptr keeps the cases independent.
    ScanController controller(nullptr, nullptr);

    QThread* promptThread = nullptr;
    classic::gui::ScanRunLocalIgnoreRecoveryPresentation seen;
    controller.setLocalIgnoreRecoveryPrompt(
        [&promptThread, &seen](const classic::gui::ScanRunLocalIgnoreRecoveryPresentation& recovery) {
            promptThread = QThread::currentThread();
            seen = recovery;
            return Choice::ResetToDefault;
        });

    const auto prompt = controller.makeLocalIgnoreRecoveryPrompt();
    QThread* callerThread = nullptr;
    const Choice choice = runOffGuiThread([&prompt, &callerThread]() {
        callerThread = QThread::currentThread();
        return prompt(classic::gui::test::recoveryPresentation(false));
    });

    QCOMPARE(choice, Choice::ResetToDefault);
    QVERIFY2(callerThread != nullptr && callerThread != QThread::currentThread(),
             "the prompt must have been requested from a worker thread");
    QCOMPARE(promptThread, QThread::currentThread());
    // The whole presentation is captured by value into the queued lambda, so every described
    // decision — and the availability attached to each — has to survive the hop to the GUI thread
    // intact. A dialog that offered the withheld decision here would be offering it on a run that
    // already reported it cannot succeed.
    QCOMPARE(seen.decisions.size(), 2);
    QVERIFY(!seen.decisions[1].available);
    QCOMPARE(seen.decisions[1].description, QStringLiteral("what resetting does"));
}

void ScanControllerRecoveryTests::destroyed_controller_resolves_to_cancel()
{
    classic::gui::ScanRunLocalIgnoreRecoveryPrompt prompt;
    {
        ScanController controller(nullptr, nullptr);
        controller.setLocalIgnoreRecoveryPrompt(
            [](const classic::gui::ScanRunLocalIgnoreRecoveryPresentation&) { return Choice::ResetToDefault; });
        prompt = controller.makeLocalIgnoreRecoveryPrompt();
    }

    // The QPointer capture goes null with the controller, so a late worker request cannot reach a
    // dangling object and cannot answer with the destructive decision the prompt used to return.
    QCOMPARE(prompt(classic::gui::test::recoveryPresentation()), Choice::Cancel);
}

void ScanControllerRecoveryTests::worker_thread_settlement_marshals_prompt_and_settles_all_outcomes_data()
{
    using State = classic::scanner::ScanRunLocalIgnoreYamlDataState;
    QTest::addColumn<int>("choiceValue");
    QTest::addColumn<bool>("cancelBeforePendingRecovery");
    QTest::addColumn<bool>("expectPrompted");
    QTest::addColumn<int>("expectedSettledState");
    QTest::addColumn<QString>("expectedTerminal");

    QTest::newRow("proceed-without-ignore")
        << static_cast<int>(Choice::ProceedWithoutIgnore) << false << true
        << static_cast<int>(State::ProceedWithoutIgnore) << QStringLiteral("completed");
    QTest::newRow("reset-to-default")
        << static_cast<int>(Choice::ResetToDefault) << false << true
        << static_cast<int>(State::ResetToDefault) << QStringLiteral("completed");
    QTest::newRow("without-decision")
        << static_cast<int>(Choice::Cancel) << false << true
        << static_cast<int>(State::RecoveryRequired) << QStringLiteral("cancelled");
    QTest::newRow("already-cancelled")
        << static_cast<int>(Choice::ResetToDefault) << true << false
        << static_cast<int>(State::RecoveryRequired) << QStringLiteral("cancelled");
}

void ScanControllerRecoveryTests::worker_thread_settlement_marshals_prompt_and_settles_all_outcomes()
{
    QFETCH(int, choiceValue);
    QFETCH(bool, cancelBeforePendingRecovery);
    QFETCH(bool, expectPrompted);
    QFETCH(int, expectedSettledState);
    QFETCH(QString, expectedTerminal);

    QTemporaryDir root;
    QVERIFY(root.isValid());
    const QDir fixture(QStringLiteral(QT_TESTCASE_SOURCEDIR "/../../tests/fixtures/crash_log_scan_run"));
    const QString databases = root.filePath(QStringLiteral("CLASSIC Data/databases"));
    QVERIFY(QDir().mkpath(databases));
    QVERIFY(QFile::copy(fixture.filePath(QStringLiteral("CLASSIC Data/databases/CLASSIC Main.yaml")),
                        QDir(databases).filePath(QStringLiteral("CLASSIC Main.yaml"))));
    QVERIFY(QFile::copy(fixture.filePath(QStringLiteral("CLASSIC Data/databases/CLASSIC Fallout4.yaml")),
                        QDir(databases).filePath(QStringLiteral("CLASSIC Fallout4.yaml"))));

    const QByteArray malformedIgnore("CLASSIC_Ignore_Fallout4: [unterminated");
    const QString ignorePath = root.filePath(QStringLiteral("CLASSIC Data/CLASSIC Ignore.yaml"));
    {
        QFile ignoreFile(ignorePath);
        QVERIFY(ignoreFile.open(QIODevice::WriteOnly | QIODevice::Truncate));
        QCOMPARE(ignoreFile.write(malformedIgnore), static_cast<qint64>(malformedIgnore.size()));
    }
    const QString crashLog = root.filePath(QStringLiteral("crash-controller-settlement.log"));
    QVERIFY(QFile::copy(fixture.filePath(QStringLiteral("valid-crash.log")), crashLog));

    const auto choice = static_cast<Choice>(choiceValue);
    ScanController controller(nullptr, nullptr);
    QThread* const guiThread = QThread::currentThread();
    QThread* promptThread = nullptr;
    bool promptCalled = false;
    QVector<classic::scanner::ScanRunLocalIgnoreRecoveryDecision> seenDecisions;
    controller.setLocalIgnoreRecoveryPrompt(
        [&promptThread, &promptCalled, &seenDecisions,
         choice](const classic::gui::ScanRunLocalIgnoreRecoveryPresentation& recovery) {
            promptThread = QThread::currentThread();
            promptCalled = true;
            seenDecisions.clear();
            for (const auto& option : recovery.decisions) {
                seenDecisions.append(option.decision);
            }
            return choice;
        });
    const auto prompt = controller.makeLocalIgnoreRecoveryPrompt();

    QThread* requestThread = nullptr;
    std::optional<classic::gui::ScanRunInstalledYamlDataPresentation> settled;
    QString terminal = QStringLiteral("none");

    QThread workerThread;
    QObject context;
    context.moveToThread(&workerThread);
    QObject::connect(&workerThread, &QThread::started, &context, [&]() {
        requestThread = QThread::currentThread();
        ScanWorker worker(prompt);
        QObject::connect(&worker, &ScanWorker::installedYamlDataResolved,
                         [&settled, &worker, cancelBeforePendingRecovery](
                             const classic::gui::ScanRunInstalledYamlDataPresentation& installed) {
                             settled = installed;
                             if (cancelBeforePendingRecovery) {
                                 worker.requestCancel();
                             }
                         });
        QObject::connect(&worker, &ScanWorker::finished,
                         [&terminal](int, int, int, const QString&) { terminal = QStringLiteral("completed"); });
        QObject::connect(&worker, &ScanWorker::cancelled,
                         [&terminal](const QString&) { terminal = QStringLiteral("cancelled"); });
        QObject::connect(&worker, &ScanWorker::noLogsFound,
                         [&terminal](const QString&) { terminal = QStringLiteral("no-crash-logs-found"); });
        QObject::connect(&worker, &ScanWorker::error,
                         [&terminal](const QString&, const QString&) { terminal = QStringLiteral("error"); });
        worker.doScan(root.path(), {crashLog});
        workerThread.quit();
    });
    workerThread.start();
    QElapsedTimer timer;
    timer.start();
    constexpr qint64 kWorkerTimeoutMs = 30'000;
    bool finishedInTime = false;
    while (true) {
        if (workerThread.wait(10)) {
            finishedInTime = true;
            break;
        }
        QCoreApplication::processEvents(QEventLoop::AllEvents, 10);
        if (timer.elapsed() >= kWorkerTimeoutMs) {
            workerThread.quit();
            workerThread.wait(1000);
            break;
        }
    }
    QVERIFY2(finishedInTime, "worker thread timed out");

    QVERIFY2(requestThread != nullptr && requestThread != guiThread,
             "ScanWorker::doScan must have run on the worker thread");
    QCOMPARE(promptCalled, expectPrompted);
    if (expectPrompted) {
        QCOMPARE(promptThread, guiThread);
        QCOMPARE(seenDecisions.size(), 2);
        QCOMPARE(seenDecisions[0], classic::scanner::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore);
        QCOMPARE(seenDecisions[1], classic::scanner::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault);
    } else {
        QCOMPARE(promptThread, nullptr);
    }

    QVERIFY(settled.has_value());
    QCOMPARE(static_cast<int>(settled->localIgnoreState), expectedSettledState);
    QCOMPARE(terminal, expectedTerminal);

    QFile finalIgnore(ignorePath);
    QVERIFY(finalIgnore.open(QIODevice::ReadOnly));
    const QByteArray finalBytes = finalIgnore.readAll();
    if (expectedSettledState == static_cast<int>(classic::scanner::ScanRunLocalIgnoreYamlDataState::ResetToDefault)) {
        QVERIFY(settled->hasLocalIgnoreReset);
        QVERIFY(QFileInfo::exists(settled->localIgnoreReset.backupPath));
        QFile backupFile(settled->localIgnoreReset.backupPath);
        QVERIFY(backupFile.open(QIODevice::ReadOnly));
        QCOMPARE(backupFile.readAll(), malformedIgnore);
        QVERIFY(finalBytes != malformedIgnore);
    } else {
        QVERIFY(!settled->hasLocalIgnoreReset);
        QCOMPARE(finalBytes, malformedIgnore);
    }
}

#include "test_suite_registry.h"
CLASSIC_GUI_REGISTER_QT_TEST("classic-gui-test-scancontroller-recovery", ScanControllerRecoveryTests)
#include "test_scancontroller_recovery.moc"
