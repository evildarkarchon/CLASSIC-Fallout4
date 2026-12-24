#include <QElapsedTimer>
#include <QFile>
#include <QPointer>
#include <QStringList>
#include <QThread>
#include <QtTest/QtTest>

#include <atomic>

#include "core/threadmanager.h"

namespace {

struct ScopedWarningCapture {
    inline static QStringList* activeWarnings = nullptr;
    inline static std::atomic<bool>* activeReleaseFlag = nullptr;
    inline static QString activeNeedle;

    QtMessageHandler previous = nullptr;
    QStringList warnings;

    ScopedWarningCapture(std::atomic<bool>* releaseFlag = nullptr, QString needle = {})
    {
        activeWarnings = &warnings;
        activeReleaseFlag = releaseFlag;
        activeNeedle = std::move(needle);
        previous = qInstallMessageHandler([](QtMsgType type, const QMessageLogContext&, const QString& msg) {
            if (type == QtWarningMsg) {
                if (activeWarnings != nullptr) {
                    activeWarnings->append(msg);
                }
                if (activeReleaseFlag != nullptr && !activeNeedle.isEmpty() && msg.contains(activeNeedle)) {
                    activeReleaseFlag->store(true, std::memory_order_release);
                }
            }
        });
    }

    ~ScopedWarningCapture()
    {
        qInstallMessageHandler(previous);
        activeWarnings = nullptr;
        activeReleaseFlag = nullptr;
        activeNeedle.clear();
    }

    ScopedWarningCapture(const ScopedWarningCapture&) = delete;
    ScopedWarningCapture& operator=(const ScopedWarningCapture&) = delete;
};

class OneShotTestWorker : public QObject {
    Q_OBJECT

public:
    explicit OneShotTestWorker(QObject* parent = nullptr)
        : QObject(parent)
    {
    }

    void run() { emit workFinished(); }

signals:
    void workFinished();
};

} // namespace

class ThreadManagerTests : public QObject {
    Q_OBJECT

private slots:
    void start_and_stop_worker_updates_running_state();
    void stopWorker_deletes_worker_after_thread_shutdown();
    void stopAll_stops_all_registered_workers();
    void stopWorker_on_missing_name_is_noop();
    void oneshot_worker_completion_reaping_clears_running_state_and_deletes_worker_and_thread();
    void stopWorker_waits_cleanly_past_warning_timeout_without_terminating();
    void threadmanager_contains_no_terminate_calls();
};

void ThreadManagerTests::start_and_stop_worker_updates_running_state()
{
    ThreadManager manager;

    manager.startWorker(QStringLiteral("scan"), new QThread(), new QObject());
    QTRY_VERIFY_WITH_TIMEOUT(manager.isRunning(QStringLiteral("scan")), 2000);

    manager.stopWorker(QStringLiteral("scan"));
    QVERIFY(!manager.isRunning(QStringLiteral("scan")));
}

void ThreadManagerTests::stopWorker_deletes_worker_after_thread_shutdown()
{
    ThreadManager manager;
    auto* worker = new QObject();
    QPointer<QObject> workerGuard(worker);

    manager.startWorker(QStringLiteral("scan"), new QThread(), worker);
    QTRY_VERIFY_WITH_TIMEOUT(manager.isRunning(QStringLiteral("scan")), 2000);

    manager.stopWorker(QStringLiteral("scan"));

    QVERIFY(!manager.isRunning(QStringLiteral("scan")));
    QTRY_VERIFY_WITH_TIMEOUT(workerGuard.isNull(), 2000);
}

void ThreadManagerTests::stopAll_stops_all_registered_workers()
{
    ThreadManager manager;

    manager.startWorker(QStringLiteral("scan"), new QThread(), new QObject());
    manager.startWorker(QStringLiteral("update"), new QThread(), new QObject());

    QTRY_VERIFY_WITH_TIMEOUT(manager.isRunning(QStringLiteral("scan")), 2000);
    QTRY_VERIFY_WITH_TIMEOUT(manager.isRunning(QStringLiteral("update")), 2000);

    manager.stopAll();

    QVERIFY(!manager.isRunning(QStringLiteral("scan")));
    QVERIFY(!manager.isRunning(QStringLiteral("update")));
}

void ThreadManagerTests::stopWorker_on_missing_name_is_noop()
{
    ThreadManager manager;
    manager.stopWorker(QStringLiteral("missing"));
    QVERIFY(!manager.isRunning(QStringLiteral("missing")));
}

void ThreadManagerTests::oneshot_worker_completion_reaping_clears_running_state_and_deletes_worker_and_thread()
{
    ThreadManager manager;

    // 1. Reap inside the completion slot right after the one-shot worker calls thread->quit().
    {
        auto* thread = new QThread();
        auto* worker = new OneShotTestWorker();
        QPointer<QThread> threadGuard(thread);
        QPointer<QObject> workerGuard(worker);

        bool callbackInvoked = false;
        bool runningDuringCallback = true;
        bool workerNullDuringCallback = false;

        connect(worker, &OneShotTestWorker::workFinished, this, [&]() {
            manager.stopWorker(QStringLiteral("oneshot"));
            runningDuringCallback = manager.isRunning(QStringLiteral("oneshot"));
            workerNullDuringCallback = workerGuard.isNull();
            callbackInvoked = true;
        });
        connect(thread, &QThread::started, worker, [worker, thread]() {
            worker->run();
            thread->quit();
        });

        manager.startWorker(QStringLiteral("oneshot"), thread, worker);
        QTRY_VERIFY_WITH_TIMEOUT(callbackInvoked, 2000);

        QVERIFY(!runningDuringCallback);
        QVERIFY(workerNullDuringCallback);
        QVERIFY(!manager.isRunning(QStringLiteral("oneshot")));
        QTRY_VERIFY_WITH_TIMEOUT(threadGuard.isNull(), 2000);
    }

    // 2. Reap after the one-shot worker's QThread has already exited its event loop.
    {
        auto* thread = new QThread();
        auto* worker = new OneShotTestWorker();
        QPointer<QThread> threadGuard(thread);
        QPointer<QObject> workerGuard(worker);
        std::atomic<bool> workDone{false};

        connect(thread, &QThread::started, worker, [worker, thread, &workDone]() {
            worker->run();
            workDone.store(true, std::memory_order_release);
            thread->quit();
        });

        manager.startWorker(QStringLiteral("already_exited"), thread, worker);
        QTRY_VERIFY_WITH_TIMEOUT(workDone.load(std::memory_order_acquire), 2000);
        QTRY_VERIFY_WITH_TIMEOUT(!manager.isRunning(QStringLiteral("already_exited")), 2000);

        manager.stopWorker(QStringLiteral("already_exited"));
        QVERIFY(!manager.isRunning(QStringLiteral("already_exited")));
        QVERIFY(workerGuard.isNull());
        QTRY_VERIFY_WITH_TIMEOUT(threadGuard.isNull(), 2000);
    }
}

void ThreadManagerTests::stopWorker_waits_cleanly_past_warning_timeout_without_terminating()
{
    ThreadManager manager;
    auto* thread = new QThread();
    auto* worker = new QObject();
    QPointer<QThread> threadGuard(thread);
    QPointer<QObject> workerGuard(worker);

    std::atomic<bool> enteredWork{false};
    std::atomic<bool> allowExit{false};
    std::atomic<bool> completedCleanly{false};

    connect(thread, &QThread::started, worker, [thread, &enteredWork, &allowExit, &completedCleanly]() {
        enteredWork.store(true, std::memory_order_release);
        QElapsedTimer guard;
        guard.start();
        while (!allowExit.load(std::memory_order_acquire) && guard.elapsed() < 15000) {
            QThread::msleep(10);
        }
        if (allowExit.load(std::memory_order_acquire)) {
            QThread::msleep(50);
            completedCleanly.store(true, std::memory_order_release);
        }
        thread->quit();
    });

    ScopedWarningCapture capture(&allowExit, QStringLiteral("slow_worker"));
    manager.startWorker(QStringLiteral("slow_worker"), thread, worker);
    QTRY_VERIFY_WITH_TIMEOUT(enteredWork.load(std::memory_order_acquire), 2000);

    manager.stopWorker(QStringLiteral("slow_worker"));

    QVERIFY2(completedCleanly.load(std::memory_order_acquire),
             "ThreadManager::stopWorker must wait cleanly without terminating the worker");
    QVERIFY(!manager.isRunning(QStringLiteral("slow_worker")));
    QVERIFY(workerGuard.isNull());
    QTRY_VERIFY_WITH_TIMEOUT(threadGuard.isNull(), 2000);

    bool sawWaitWarning = false;
    bool sawTerminatedWarning = false;
    for (const QString& warning : capture.warnings) {
        if (warning.contains(QStringLiteral("slow_worker"))) {
            sawWaitWarning = true;
            if (warning.contains(QStringLiteral("terminated"), Qt::CaseInsensitive)) {
                sawTerminatedWarning = true;
            }
        }
    }
    QVERIFY2(sawWaitWarning, qPrintable(QStringLiteral("Expected timeout warning for slow_worker, got: %1")
                                            .arg(capture.warnings.join(QStringLiteral(" | ")))));
    QVERIFY2(!sawTerminatedWarning, qPrintable(QStringLiteral("Warning must not report forced termination: %1")
                                                   .arg(capture.warnings.join(QStringLiteral(" | ")))));
}

void ThreadManagerTests::threadmanager_contains_no_terminate_calls()
{
    for (const QString& relativePath : {
             QStringLiteral("/../src/core/threadmanager.h"),
             QStringLiteral("/../src/core/threadmanager.cpp"),
         }) {
        const QString fullPath = QStringLiteral(QT_TESTCASE_SOURCEDIR) + relativePath;
        QFile file(fullPath);
        QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
                 qPrintable(QStringLiteral("Unable to read %1").arg(fullPath)));
        const QString sourceText = QString::fromUtf8(file.readAll());
        QVERIFY2(!sourceText.contains(QStringLiteral("terminate(")),
                 qPrintable(QStringLiteral("%1 must not call QThread::terminate()").arg(fullPath)));
    }
}

#include "test_suite_registry.h"
CLASSIC_GUI_REGISTER_QT_GUILESS_TEST("classic-gui-test-threadmanager", ThreadManagerTests)
#include "test_threadmanager.moc"
